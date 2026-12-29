"""Send to OpenSpindle hands setups to OpenSpindle: posted with the Z1 post through temporary NC
programs, with their setup's model meshed in the setup's WCS, for OpenSpindle to show on the plate.
List the designs of the active Fusion project for OpenSpindle's Home, and send every setup of one
with toolpaths when OpenSpindle asks, opening it first when it is not open. Send fixture
to OpenSpindle hands a design (or an occurrence of it) to OpenSpindle's fixture library: its parts,
slider joints and points named os:…, and as a tree of nodes with generic joints and the geometry
of its points. A setup's tree (its WCS, part and fixtures with their poses and joint values) goes
to OpenSpindle's post in the setup file."""

from array import array
import base64
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
import threading
import time
import traceback

import adsk.cam
import adsk.core
import adsk.fusion

from .bridge_server import (
    BridgeError, MAX_DOCUMENT_ID, MAX_DOCUMENTS, MAX_MODEL_BYTES, MAX_PROGRAM_BYTES,
    MAX_PROJECT_PATH, MAX_SEND_SETUPS, NC_EXTENSIONS, PAIRED, SnapshotBridge, UNANSWERED,
)


# OpenSpindle's panel, on Manufacture's Milling tab after its Manage panel.
_PANEL_ID = "OpenSpindleBridgePanel"
_MILLING_TAB_ID = "MillingTab"
_MANAGE_PANEL_ID = "CAMManagePanel"
_CONNECTION_ID = "OpenSpindleBridgeConnection"
_SEND_ID = "OpenSpindleBridgeSend"
_SEND_SEPARATOR_ID = "OpenSpindleBridgeSendSeparator"
_SEND_FIXTURE_ID = "OpenSpindleBridgeSendFixture"
_TOOL_PROGRAMS_ID = "OpenSpindleBridgeToolPrograms"
# An NC program made of a setup by tool keeps the setup's id in this attribute: making them again
# replaces it, and leaves the user's own NC programs alone.
_TOOL_PROGRAMS_GROUP = "OpenSpindle"
_TOOL_PROGRAMS_NAME = "toolRunOf"
# The settings of the document's Z1 NC program a program made by tool takes, besides its post's.
_TOOL_PROGRAM_SETTINGS = (
    "nc_program_output_folder", "nc_program_nc_extension", "nc_program_openInEditor",
    "nc_program_postToFusionTeam",
)
# Where a document keeps the OpenSpindle project its setups were sent to.
_LINK_GROUP = "OpenSpindle"
_LINK_NAME = "project"
_EVENT_ID = "OpenSpindleBridgeMainThreadRequest"
_bridge = None
_handlers = []
_custom_event = None
_custom_handler = None
_marking_handler = None
# Setups sent to OpenSpindle by send id, while their sends last: (document, setup).
_sends = {}
# Fixtures sent to OpenSpindle by send id, while their sends last: (document, the occurrence sent
# or None for the whole design, its name, its up axis "y" or "z").
_fixture_sends = {}


def _application():
    return adsk.core.Application.get()


def _pairings_path():
    # Where the OpenSpindle apps paired with this add-in are kept across Fusion sessions: the
    # user's application data, not the add-in's own folder.
    if sys.platform == "win32":
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
    else:
        base = Path.home() / "Library" / "Application Support"
    return base / "OpenSpindle Bridge" / "pairings.json"


def _dark_theme():
    # Whether Fusion shows its dark blue or dark gray theme, whose toolbars need light icons.
    try:
        theme = _application().preferences.generalPreferences.userInterfaceTheme
    except Exception:
        return False
    themes = adsk.core.UserInterfaceThemes
    return theme in (themes.DarkBlueUserInterfaceTheme, themes.DarkGrayUserInterfaceTheme)


def _icons(name):
    # A command's icon folder (16x16.png and the larger sizes Fusion asks for), beside this file:
    # its light copy (`<name>-on-dark`) in a dark theme.
    folder = f"{name}-on-dark" if _dark_theme() else name
    return os.path.join(os.path.dirname(os.path.abspath(__file__)), "resources", folder)


def _show_error(message):
    _application().userInterface.messageBox(message, "OpenSpindle")


def _display_name(value, fallback):
    return re.sub(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff]", " ", str(value)).strip()[:200] or fallback


def _program_reference(document, program):
    # What finds a setup again in a later session, when OpenSpindle updates the operations sent
    # of it: its document's lineage id (the same for all versions; None while the document was
    # never saved) and its id, which saving and reloading keep.
    try:
        operation_id = int(program.operationId)
    except Exception:
        operation_id = None
    return {"documentId": _data_file_id(document), "operationId": operation_id}


def _data_file_id(document):
    # The id of the data file an open document is of; None while it was never saved.
    try:
        data_file = document.dataFile if document.isSaved else None
        return str(data_file.id)[:500] if data_file else None
    except Exception:
        return None


_SPLIT_PROPERTY = "splitFile"
_SPLIT_OUTPUT = (
    "The post wrote several files, such as one per tool or toolpath. In Fusion, set the "
    "NC program's post property Split file to No splitting and try again: OpenSpindle "
    "splits programs itself. Posts with separate subprogram files are not supported."
)
_SUBPROGRAM_CALL = re.compile(r"\b(?:M0*98|M198|G65)(?![\d.])", re.IGNORECASE)
_MOTION = re.compile(r"(?:^|\s)(?:G0*[0-3](?![\d.])|[XYZ][+-]?[\d.])", re.IGNORECASE)


def _without_splitting(program):
    # Posts that can write a file per tool or toolpath (Makera's "Split file") post one file
    # for OpenSpindle, which splits programs itself when importing them. Returns what restores
    # the post's setting, or None when it has no such setting or it is off already.
    try:
        parameters = program.postParameters
        parameter = parameters.itemByName(_SPLIT_PROPERTY) if parameters else None
        if not parameter or parameter.value.value == "none":
            return None
        previous = parameter.value.value
        parameter.value.value = "none"
        if not program.updatePostParameters(parameters):
            return None
    except Exception:
        return None

    def restore():
        again = program.postParameters
        setting = again.itemByName(_SPLIT_PROPERTY)
        setting.value.value = previous
        if not program.updatePostParameters(again):
            raise RuntimeError("Fusion refused the post setting back.")

    return restore


# What OpenSpindle's posts read of the setup that Fusion does not give a post, its Part Position
# distances, its fixtures, and what its parameters say of its stock, Part Position and WCS
# (`_placement`): for the OpenSpindle edition of Makera's Z1 post a file beside the program, in the
# folder it posts to; for OpenSpindle's cascading post (post/OpenSpindle.cps) a file in the
# program's sidecar folder (`_sidecar_folder`), <program>.setup.json.
# Fusion's API gives lengths in centimetres; the file holds millimetres.
_SETUP_FILE = "openspindle-setup.json"
_MAX_FIXTURES = 32

# OpenSpindle's cascading post, which the add-in keeps in Fusion's local post library. Run as an NC
# program's cascading post, it writes no NC but a sidecar of OpenSpindle's markers:
# <Fusion 360 CAM>/OpenSpindle/<document's lineage id>/<program name>.openspindle, both names made
# fit for a file name (`_file_safe`), as the post and the app make them.
_POST_NAME = "OpenSpindle.cps"
_SIDECAR_FOLDER = "OpenSpindle"
_SIDECAR_EXTENSION = ".openspindle"
_SETUP_ENDING = ".setup.json"
_MAX_SIDECAR_BYTES = 256 * 1024
# The NC program's settings for a cascading post. Fusion's API has no property for them; its NC
# program dialog keeps them as these parameters.
_USE_CASCADING = "nc_program_useCascadingPost"
_CASCADING_POST = "nc_program_cascadingPost"


def _cam_folder():
    # Fusion's CAM folder, which holds its local post library (Posts): in the user's application
    # data, as Fusion keeps it on macOS and Windows.
    if sys.platform == "win32":
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
    else:
        base = Path.home() / "Library" / "Application Support"
    return base / "Autodesk" / "Fusion 360 CAM"


def _file_safe(text, fallback):
    # A text fit for a file name, as OpenSpindle's post and app make it: each run of characters
    # other than ASCII letters, digits, space, ".", "_" and "-" one "_", no space or dot at either
    # end, at most 100 characters, a name Windows reserves for a device taken with "_" before it;
    # `fallback` when nothing remains.
    safe = re.sub(r"^[ .]+|[ .]+$", "", re.sub(r"[^A-Za-z0-9 ._-]+", "_", str(text)))
    safe = re.sub(r"[ .]+$", "", safe[:100])
    if not safe:
        return fallback
    if re.fullmatch(r"(?i)con|prn|aux|nul|com[0-9]|lpt[0-9]", safe):
        safe = "_" + safe
    return safe


def _sidecar_folder(document):
    # Where OpenSpindle's post writes a document's sidecars and reads its setup files: a folder per
    # document, by its lineage id, the post's "datafile-id" ("unsaved" for one never saved).
    return _cam_folder() / _SIDECAR_FOLDER / _file_safe(_data_file_id(document) or "", "unsaved")


def _install_post():
    # Puts OpenSpindle's cascading post into Fusion's local post library, or updates it there, when
    # Fusion's CAM folder is there. Logs what it did; a post that cannot be installed never keeps
    # the add-in from starting.
    source = Path(__file__).resolve().parent / "post" / _POST_NAME
    cam = _cam_folder()
    try:
        if not cam.is_dir():
            _log(f"Fusion's CAM folder is not at {cam}, so OpenSpindle's post was not installed.")
            return
        contents = source.read_bytes()
        posts = cam / "Posts"
        target = posts / _POST_NAME
        if target.is_file() and target.read_bytes() == contents:
            _log(f"OpenSpindle's post in {target} is up to date.")
            return
        posts.mkdir(exist_ok=True)
        written = target.with_name(target.name + ".tmp")
        written.write_bytes(contents)
        os.replace(written, target)
        _log(f"Installed OpenSpindle's post in {target}.")
    except OSError:
        _log(
            f"Could not install OpenSpindle's post in {cam}: {traceback.format_exc()}",
            adsk.core.LogLevels.WarningLogLevel,
        )


def _parameter_text(parameters, name):
    # An NC program parameter's value as a text, None when it has none.
    try:
        parameter = parameters.itemByName(name)
        return None if parameter is None else str(parameter.value.value)
    except Exception:
        return None


def _with_cascading(program):
    # Turns the NC program's cascading post on for this post when one is chosen and it is off.
    # Fusion's API cannot choose the post itself: the user chooses OpenSpindle once as the NC
    # program's cascading post. Returns what turns it off again, or None when nothing changed.
    try:
        parameters = program.parameters
        use = parameters.itemByName(_USE_CASCADING)
        if use is None:
            _log("This Fusion keeps no cascading post setting on its NC programs.")
            return None
        chosen = _parameter_text(parameters, _CASCADING_POST)
        on = bool(use.value.value)
        _log(f"Cascading post: {'on' if on else 'off'}, {chosen!r}.")
        if on or not chosen:
            return None
        use.value.value = True
    except Exception:
        _log("Cascading post: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)
        return None

    def restore():
        program.parameters.itemByName(_USE_CASCADING).value.value = False

    return restore


def _copy_cascading(source, program):
    # The source program's cascading post on a program the add-in makes, as far as Fusion takes
    # it; where the source has none chosen, OpenSpindle's own post from the local post library.
    if source is not None:
        for name in (_CASCADING_POST, _USE_CASCADING):
            try:
                value = source.parameters.itemByName(name)
                setting = program.parameters.itemByName(name)
                if value is not None and setting is not None:
                    setting.value.value = value.value.value
            except Exception:
                _log(f"Send: {name} was not copied: {traceback.format_exc()}")
    if _parameter_text(program.parameters, _CASCADING_POST) or not (_cam_folder() / "Posts" / _POST_NAME).is_file():
        return
    try:
        program.parameters.itemByName(_CASCADING_POST).value.value = "user://" + _POST_NAME
        program.parameters.itemByName(_USE_CASCADING).value.value = True
        _log("Cascading post: OpenSpindle's chosen, as no NC program had one")
    except Exception:
        _log("Cascading post: OpenSpindle's could not be chosen: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)


def _read_sidecar(folder, name, since):
    # The sidecar OpenSpindle's post wrote for the program `name` in `folder` during this post
    # (changed at `since` or later), else the one it wrote there for another name then (a program
    # name the post sees otherwise); None without one. At most _MAX_SIDECAR_BYTES, as UTF-8.
    try:
        expected = folder / (_file_safe(name, "program") + _SIDECAR_EXTENSION)
        written = [expected] if expected.is_file() and expected.stat().st_mtime >= since else [
            path for path in folder.glob("*" + _SIDECAR_EXTENSION)
            if path.is_file() and path.stat().st_mtime >= since
        ]
        if not written:
            return None
        path = max(written, key=lambda item: item.stat().st_mtime)
        with path.open("rb") as file:
            data = file.read(_MAX_SIDECAR_BYTES + 1)
        if len(data) > _MAX_SIDECAR_BYTES:
            _log(f"The sidecar {path} is too large to send.", adsk.core.LogLevels.WarningLogLevel)
            return None
        _log(f"Sidecar: {path}")
        return data.decode("utf-8", errors="replace")
    except OSError:
        _log("Could not read the sidecar: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)
        return None


def _log(message, level=adsk.core.LogLevels.InfoLogLevel):
    # Fusion's own log file, where imports can be traced afterwards.
    try:
        _application().log("OpenSpindle: " + message, level, adsk.core.LogTypes.FileLogType)
    except Exception:
        pass


# Fusion's API gives lengths in centimetres: the one conversion to the millimetres OpenSpindle takes.
_CM_TO_MM = 10.0


def _millimetres(centimetres):
    return round(float(centimetres) * _CM_TO_MM, 4)


def _part_position(setup):
    # The setup's Part Position distances along X, Y and Z in millimetres; None without them.
    distances = []
    for name in ("job_positionXOffset", "job_positionYOffset", "job_positionZOffset"):
        parameter = setup.parameters.itemByName(name)
        if not parameter:
            return None
        distances.append(_millimetres(parameter.value.value))
    return distances


def _solid_bodies(model):
    # A fixture's solid bodies, its child occurrences' too, in the design's coordinates.
    body = adsk.fusion.BRepBody.cast(model)
    if body:
        return [body] if body.isSolid else []
    occurrence = adsk.fusion.Occurrence.cast(model)
    if not occurrence:
        return []
    bodies = [item for item in occurrence.bRepBodies if item.isSolid]
    for child in occurrence.childOccurrences:
        bodies.extend(_solid_bodies(child))
    return bodies


def _fixture_box(model):
    # The box of a fixture's solid bodies, the visible ones when it has any. An occurrence's own
    # box takes in its sketches and work geometry too, which can reach far past the fixture.
    bodies = _solid_bodies(model)
    shown = [body for body in bodies if body.isVisible] or bodies
    if not shown:
        return model.boundingBox
    box = shown[0].boundingBox.copy()
    for body in shown[1:]:
        box.combine(body.boundingBox)
    return box


def _frame_of(matrix):
    # A Fusion Matrix3D as a frame: its origin and its X, Y and Z axes (the images of the unit
    # vectors), in the matrix's own unit.
    origin, x_axis, y_axis, z_axis = matrix.getAsCoordinateSystem()
    return list(origin.asArray()), [list(axis.asArray()) for axis in (x_axis, y_axis, z_axis)]


def _frame_turn(frame, vector):
    axes = frame[1]
    return [sum(vector[i] * axes[i][k] for i in range(3)) for k in range(3)]


def _frame_apply(frame, point):
    turned = _frame_turn(frame, point)
    return [frame[0][k] + turned[k] for k in range(3)]


def _frame_compose(outer, inner):
    # `inner`, a frame in `outer`, in the frame `outer` is in.
    return _frame_apply(outer, inner[0]), [_frame_turn(outer, axis) for axis in inner[1]]


def _frame_inverse(frame):
    axes = [[frame[1][i][k] for i in range(3)] for k in range(3)]
    turned = _frame_turn((None, axes), frame[0])
    return [-value for value in turned], axes


def _setup_fixture_tree(model, to_wcs):
    # One fixture of the setup as a marked subtree: {"id" (its occurrence's name), "component" (its
    # component's name; none for a body of the design's own component), "frame" (in the WCS now, as
    # the setup's fixtures have it), "nodes" (each occurrence below it, parents first, as {"path"
    # (the ids from the fixture), "name", "frame" (in its parent's now: the pose the manufacture
    # model has it in), "visible"}) and "joints" (Fusion's, as `_tree_joint` says them, with their
    # values now)}. `to_wcs` takes the design's frame (millimetres) to the WCS's.
    # The selected occurrence, or the one a selected body is in; None for a body of the design's own
    # component. (Not up to the first design placed by reference: a manufacture model holds the
    # whole design as one, so that is "Manufacturing Model 1:2", not the vise.)
    occurrence = adsk.fusion.Occurrence.cast(model) or getattr(model, "assemblyContext", None)
    if occurrence is None:
        return {"id": _display_name(model.name, "Fixture"), "frame": _frame_json(to_wcs), "nodes": [], "joints": []}
    nodes = _tree_nodes(None, occurrence)
    in_design = _frame_of(occurrence.transform2)
    return {
        "id": _display_name(occurrence.name, "Fixture"),
        "component": _display_name(occurrence.component.name, "Fixture"),
        "frame": _frame_json(_frame_compose(to_wcs, ([value * _CM_TO_MM for value in in_design[0]], in_design[1]))),
        "nodes": [
            {
                "path": node["path"],
                "name": _display_name(node["component"].name, "Part"),
                "frame": _node_frame(nodes, node),
                "visible": _node_visible(node),
            }
            for node in nodes[1:]
        ],
        "joints": _tree_joints(None, occurrence, nodes),
    }


def _setup_tree(setup):
    # What the setup says of its tree for OpenSpindle's post, which writes it as TREE_* markers:
    # {"version": 1, "wcs" (its frame in the design), "part" ({"name", "frame": the design's own
    # frame in the WCS, where the part, meshed in the design's coordinates, sits}), "fixtures"
    # (`_setup_fixture_tree`)}.
    wcs = _wcs_frame(setup)
    to_wcs = _frame_inverse(wcs)
    fixtures = []
    if setup.fixtureEnabled:
        models = setup.fixtures
        for index in range(min(models.count, _MAX_FIXTURES)):
            model = models.item(index)
            if not model or _fixture_box(model) is None:
                continue
            try:
                fixtures.append(_setup_fixture_tree(model, to_wcs))
            except Exception:
                _log(
                    f"Could not read the tree of {getattr(model, 'name', 'a fixture')}: {traceback.format_exc()}",
                    adsk.core.LogLevels.WarningLogLevel,
                )
    return {
        "version": 1,
        "wcs": _frame_json(wcs),
        "part": {"name": _fixture_default_name(_application().activeDocument, None), "frame": _frame_json(to_wcs)},
        "fixtures": fixtures,
    }


def _parameter(setup, name):
    # A setup parameter's value as Fusion gives it, or None when the setup has no such parameter
    # or it cannot be read (logged), which leaves out only that item.
    try:
        parameter = setup.parameters.itemByName(name)
        return parameter.value.value if parameter else None
    except Exception:
        _log(f"Could not read the setup's {name}: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
        return None


def _choice(setup, name):
    # A choice parameter's value, Fusion's own name for it (such as "stockPoint"), or None.
    value = _parameter(setup, name)
    return value if isinstance(value, str) and value else None


def _length(setup, name):
    # A length parameter in millimetres, or None.
    value = _parameter(setup, name)
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return _millimetres(value)


def _picked_point(setup, name, point):
    # The entity a point picker holds, as {"kind", "point"}: a vertex, a sketch point, a
    # construction point, or a circular edge's centre, its point in the WCS in millimetres
    # (`point`, from `_wcs`). None without one, or for an entity with no single point.
    picked = _parameter(setup, name)
    entity = picked[0] if isinstance(picked, (list, tuple)) and picked else None
    if entity is None:
        return None
    found = None
    vertex = adsk.fusion.BRepVertex.cast(entity)
    sketch_point = adsk.fusion.SketchPoint.cast(entity)
    construction = adsk.fusion.ConstructionPoint.cast(entity)
    edge = adsk.fusion.BRepEdge.cast(entity)
    if vertex:
        found = ("vertex", vertex.geometry)
    elif sketch_point:
        found = ("sketchPoint", sketch_point.worldGeometry)
    elif construction:
        found = ("constructionPoint", construction.geometry)
    elif edge:
        center = getattr(edge.geometry, "center", None)
        if center is None:
            evaluator = edge.evaluator
            ok, start, end = evaluator.getParameterExtents()
            if ok:
                ok, center = evaluator.getPointAtParameter((start + end) / 2)
                center = center if ok else None
        found = ("edge", center) if center is not None else None
    if found is None or found[1] is None:
        return None
    return {"kind": found[0], "point": [round(value, 4) for value in point(*found[1].asArray())]}


def _placement(setup):
    # What the setup's parameters say of where its stock, part and work origin are, for the
    # post's setup markers (writeSetupMarkers in Z1.cps), version 1: Fusion's own names for its
    # modes and box points, lengths in millimetres, the stock box and a picked WCS point in the
    # WCS, the Part Position distances along the design's axes. Each item only when the setup
    # holds it and it applies (a relative stock's offsets, a cylinder's diameters); nothing is
    # assumed.
    point, _direction = _wcs(setup)
    stock = {}
    stock_mode = _choice(setup, "job_stockMode")
    if stock_mode:
        stock["mode"] = stock_mode
    bounds = [
        _length(setup, name)
        for name in ("stockXLow", "stockYLow", "stockZLow", "stockXHigh", "stockYHigh", "stockZHigh")
    ]
    if all(value is not None for value in bounds):
        stock["bounds"] = {"lower": bounds[:3], "upper": bounds[3:]}
    model_bounds = [
        _length(setup, name)
        for name in ("surfaceXLow", "surfaceYLow", "surfaceZLow", "surfaceXHigh", "surfaceYHigh", "surfaceZHigh")
    ]
    model_box = (
        {"lower": model_bounds[:3], "upper": model_bounds[3:]}
        if all(value is not None for value in model_bounds)
        else None
    )
    if stock_mode == "default" or (stock_mode or "").startswith("relative"):
        offsets = {}
        offset_mode = _choice(setup, "job_stockOffsetMode")
        if offset_mode:
            offsets["mode"] = offset_mode
        for key, name in (
            ("sides", "job_stockOffsetSides"),
            ("top", "job_stockOffsetTop"),
            ("bottom", "job_stockOffsetBottom"),
            ("xFront", "job_stockOffsetXFront"),
            ("xBack", "job_stockOffsetXBack"),
            ("yFront", "job_stockOffsetYFront"),
            ("yBack", "job_stockOffsetYBack"),
            ("zFront", "job_stockOffsetZFront"),
            ("zBack", "job_stockOffsetZBack"),
        ):
            value = _length(setup, name)
            if value is not None:
                offsets[key] = value
        if offsets:
            stock["offsets"] = offsets
    if "cylinder" in (stock_mode or "") or "tube" in (stock_mode or ""):
        cylinder = {}
        diameter = _length(setup, "job_stockDiameter")
        if diameter is not None:
            cylinder["diameter"] = diameter
        inner = _length(setup, "job_stockDiameterInner") if "tube" in stock_mode else None
        if inner is not None:
            cylinder["innerDiameter"] = inner
        if cylinder:
            stock["cylinder"] = cylinder

    part = {}
    enabled = _parameter(setup, "job_position")
    if isinstance(enabled, bool):
        part["enabled"] = enabled
    attach_mode = _choice(setup, "job_positionReference_origin_mode")
    if attach_mode:
        part["attachMode"] = attach_mode
        attach_box_point = _choice(setup, "job_positionReference_origin_boxPoint")
        if attach_mode != "point" and attach_box_point:
            part["attachBoxPoint"] = attach_box_point
        picked_part = _picked_point(setup, "job_positionReference_origin_point", point) if attach_mode == "point" else None
        if picked_part:
            part["point"] = picked_part
    distances = _part_position(setup)
    if distances is not None:
        part["distances"] = distances

    wcs = {}
    origin_mode = _choice(setup, "wcs_origin_mode")
    if origin_mode:
        wcs["originMode"] = origin_mode
        origin_box_point = _choice(setup, "wcs_origin_boxPoint")
        if origin_mode not in ("point", "modelOrigin") and origin_box_point:
            wcs["originBoxPoint"] = origin_box_point
        picked = _picked_point(setup, "wcs_origin_point", point) if origin_mode == "point" else None
        if picked:
            wcs["originPoint"] = picked
    orientation_mode = _choice(setup, "wcs_orientation_mode")
    if orientation_mode:
        wcs["orientationMode"] = orientation_mode
    work_offset = _parameter(setup, "job_workOffset")
    if isinstance(work_offset, int) and not isinstance(work_offset, bool):
        wcs["workOffset"] = work_offset

    placement = {"version": 1, "stock": stock, "partPosition": part, "wcs": wcs}
    if model_box:
        placement["modelBox"] = model_box
    return placement


def _log_placement_parameters(setup):
    # Every setup parameter of where the part, the fixture and the table are, as Fusion names and
    # shows it (name, title, expression, value), so what the setup says can be read in the log.
    words = ("position", "attach", "fixture", "table", "wcs_")
    try:
        parameters = setup.parameters
        for index in range(parameters.count):
            parameter = parameters.item(index)
            name = str(parameter.name) if parameter else ""
            if not any(word in name.lower() for word in words):
                continue
            try:
                value = parameter.value.value
            except Exception:
                value = "?"
            _log(f"Setup parameter {name} ({parameter.title!r}): {parameter.expression!r} = {value!r}")
    except Exception:
        _log("Could not list the setup's parameters: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)


def _write_setup(setup, paths):
    # Writes what the posts read of the setup to each of `paths` (beside the program for the Z1
    # post, in its sidecar folder for OpenSpindle's), and logs it. What cannot be read is left
    # out, and logged: the post then writes what it can.
    found = {}
    for key, read in (
        ("partPosition", _part_position), ("placement", _placement), ("tree", _setup_tree),
    ):
        try:
            value = read(setup)
            if value is not None:
                found[key] = value
        except Exception:
            _log(
                f"Could not read the setup's {key}: {traceback.format_exc()}",
                adsk.core.LogLevels.WarningLogLevel,
            )
    text = json.dumps(found)
    _log("Setup for the post: " + text)
    _log_placement_parameters(setup)
    for path in paths:
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        except OSError:
            _log(f"Could not write the setup for the post to {path}.", adsk.core.LogLevels.WarningLogLevel)


def _whole_program(contents):
    # A program file of its own: moves in it, and no call to a subprogram in another file.
    code = [re.sub(r"\([^)]*\)|;.*$", "", line) for line in contents.splitlines()]
    return any(_MOTION.search(line) for line in code) and not any(
        _SUBPROGRAM_CALL.search(line) for line in code
    )


def _parent_setup(entity):
    # The setup an operation, folder or pattern is in; None for anything else, and for one whose
    # setup Fusion cannot say (it raises for some selected entities, "InternalValidationError :
    # parent").
    try:
        operation = adsk.cam.OperationBase.cast(entity)
        setup = operation.parentSetup if operation is not None else None
        return setup if setup is not None and setup.isValid else None
    except Exception:
        return None


def _program_setup(program):
    # The one setup an NC program's operations belong to.
    setups = {}
    for entry in program.operations:
        setup = adsk.cam.Setup.cast(entry)
        if setup is None:
            setup = _parent_setup(entry)
        if setup is None:
            raise ValueError("Every NC program operation must belong to one setup.")
        setups[setup.operationId] = setup
    if len(setups) != 1:
        raise ValueError("Import an NC program containing exactly one setup, using G54.")
    (setup,) = setups.values()
    return setup


def _posted_operations(items):
    # The operations an NC program of `items` (setups, folders, patterns, operations) posts, in
    # their order; suppressed ones left out.
    found = []
    for item in items:
        if item is None or _is_suppressed(item):
            continue
        operation = adsk.cam.Operation.cast(item)
        if operation is not None:
            found.append(operation)
            continue
        inside = getattr(item, "allOperations", None) or getattr(item, "children", None)
        if inside is not None:
            found.extend(_posted_operations([inside.item(index) for index in range(inside.count)]))
    return found


# An operation's speeds and feedrates as OpenSpindle shows them: its key there, Fusion's parameter
# and the parameter's type (rpm, mm/min).
_FEEDS = (
    ("spindleSpeed", "tool_spindleSpeed", "RotationalVelocityValueType"),
    ("rampSpindleSpeed", "tool_rampSpindleSpeed", "RotationalVelocityValueType"),
    ("cutting", "tool_feedCutting", "LinearVelocityValueType"),
    ("leadIn", "tool_feedEntry", "LinearVelocityValueType"),
    ("leadOut", "tool_feedExit", "LinearVelocityValueType"),
    ("transition", "tool_feedTransition", "LinearVelocityValueType"),
    ("ramp", "tool_feedRamp", "LinearVelocityValueType"),
    ("plunge", "tool_feedPlunge", "LinearVelocityValueType"),
)


def _operation_feeds(operation):
    # A posted operation as OpenSpindle shows it: {"name", "feeds": {key: value or None}}, its
    # name as the Z1 post heads its toolpath (its comment, without parentheses), which OpenSpindle
    # names the part split off of it, and each value Fusion's parameter where it has it as rpm or
    # mm/min (`_FEEDS`).
    feeds = {}
    for key, name, kind in _FEEDS:
        parameter = operation.parameters.itemByName(name)
        value = adsk.cam.FloatParameterValue.cast(parameter.value) if parameter is not None else None
        wanted = getattr(adsk.cam.FloatParameterValueTypes, kind)
        feeds[key] = float(value.value) if value is not None and value.type == wanted else None
    heading = re.sub(r"[()]", "", _display_name(operation.name, "Operation"))
    return {"name": heading, "feeds": feeds}


def _unposted(operations):
    # Why Fusion would not post `operations`: one still generating, failed, or without a current
    # toolpath. None when each has one.
    for operation in operations:
        name = _display_name(operation.name, "Operation")
        if operation.isGenerating:
            return f"{name} is still generating in Autodesk Fusion. Send again when it is done."
        if operation.hasError:
            error = (operation.error or "").strip()
            return f"{name} failed to generate in Autodesk Fusion" + (f": {error}" if error else ".")
        if not operation.hasToolpath or not operation.isToolpathValid:
            return f"{name} has no current toolpath. Generate it in Autodesk Fusion, then send again."
    return None


def _refused(program_name, operations):
    # What to say when Fusion posts nothing of an NC program whose operations all have toolpaths,
    # and what is logged of it: its operations and their tools, and the tools it changes between,
    # as Fusion for Personal Use posts no tool change.
    tools = sorted({_tool_number(operation) for operation in operations} - {None})
    names = [_display_name(operation.name, "Operation") for operation in operations]
    shown = ", ".join(names[:4]) + (f" and {len(names) - 4} more" if len(names) > 4 else "")
    with_tools = shown + (" (" + ", ".join(f"T{tool}" for tool in tools) + ")" if tools else "")
    _log(
        f"Post refused: {program_name}: " + ", ".join(names) + "; tools "
        + (", ".join(f"T{tool}" for tool in tools) or "unknown"),
        adsk.core.LogLevels.WarningLogLevel,
    )
    if len(tools) > 1:
        return (
            f"Fusion could not post {with_tools}, which changes tools. "
            "Autodesk Fusion for Personal Use posts no tool change."
        )
    return f"Fusion could not post {with_tools}. Post it from Autodesk Fusion to see why."


def _post_snapshot(document, program, program_id, ensure_live):
    if not program.isValid:
        raise BridgeError(410, "The setup's NC program is no longer available. Send it to OpenSpindle again.")
    if program.postConfiguration is None:
        raise ValueError("Choose a machine post processor in the NC program first.")
    setup = _program_setup(program)

    parameters = program.parameters
    file_parameter = parameters.itemByName("nc_program_filename")
    folder_parameter = parameters.itemByName("nc_program_output_folder")
    editor_parameter = parameters.itemByName("nc_program_openInEditor")
    if not file_parameter or not folder_parameter or not editor_parameter:
        raise ValueError("This NC program does not expose the required posting parameters.")

    extension_parameter = parameters.itemByName("nc_program_nc_extension")
    extension = extension_parameter.value.value if extension_parameter else ""
    if not extension:
        extension = program.postConfiguration.extension
    extension = "." + str(extension).lstrip(".").lower()
    if extension not in NC_EXTENSIONS:
        raise ValueError("Choose a post that outputs .nc, .cnc, .gcode, .tap, or .ngc files.")

    original_name = str(file_parameter.value.value)
    stem = re.sub(r"[^A-Za-z0-9 ._-]", "_", original_name).strip(" ._")
    if not stem or not stem[0].isalnum():
        stem = "program_" + stem
    stem = stem[:180]
    program_name = _display_name(program.name, "NC program")
    document_name = _display_name(document.name, "Untitled")
    overrides = []
    restore_splitting = None
    restore_cascading = None
    # Where OpenSpindle's cascading post reads the setup and writes its sidecar, by the name the
    # post knows the program by (its "Program name or number"). Only with Fusion's CAM folder.
    sidecar_folder = _sidecar_folder(document) if _cam_folder().is_dir() else None
    post_name = _parameter_text(parameters, "nc_program_name") or ""
    sidecar_setup = (
        sidecar_folder / (_file_safe(post_name, "program") + _SETUP_ENDING) if sidecar_folder else None
    )

    with tempfile.TemporaryDirectory(prefix="openspindle-fusion-") as directory:
        values = [
            (folder_parameter, directory.replace("\\", "/")),
            (file_parameter, stem),
            (editor_parameter, False),
        ]
        # Keep the export local and preserve a saved NC program after posting.
        # Older Fusion releases may not expose these optional parameters.
        for name, value in (
            ("nc_program_postToFusionTeam", False),
            ("nc_program_createInBrowser", True),
        ):
            parameter = parameters.itemByName(name)
            if parameter:
                values.append((parameter, value))
        try:
            ensure_live()
            if _application().activeDocument != document or not program.isValid:
                raise BridgeError(410, "The sent setup's document changed. Send it to OpenSpindle again.")
            for parameter, value in values:
                overrides.append((parameter, parameter.value.value))
                parameter.value.value = value
            restore_splitting = _without_splitting(program)
            restore_cascading = _with_cascading(program)
            _write_setup(setup, [Path(directory) / _SETUP_FILE] + ([sidecar_setup] if sidecar_setup else []))
            if sidecar_folder is not None:
                # A sidecar of an earlier post is never taken for this one's.
                try:
                    (sidecar_folder / (_file_safe(post_name, "program") + _SIDECAR_EXTENSION)).unlink(missing_ok=True)
                except OSError:
                    _log("Could not remove an earlier sidecar: " + traceback.format_exc())
            # What Fusion would refuse to post is said by name; an operation with only a warning
            # posts, as from Fusion's Post dialog.
            operations = _posted_operations(program.operations)
            unposted = _unposted(operations)
            if unposted:
                raise ValueError(unposted)
            options = adsk.cam.NCProgramPostProcessOptions.create()
            options.postProcessExecutionBehavior = (
                adsk.cam.PostProcessExecutionBehaviors.PostProcessExecutionBehavior_PostAll
            )
            options.isFailOnToolNumberDuplication = True
            ensure_live()
            # Filesystem times can be a second or two coarse.
            posted_since = time.time() - 2
            if not program.postProcess(options):
                raise ValueError(_refused(program_name, operations))
        finally:
            restore_errors = []
            if restore_splitting is not None:
                try:
                    restore_splitting()
                except Exception:
                    restore_errors.append(_SPLIT_PROPERTY)
            if restore_cascading is not None:
                try:
                    restore_cascading()
                except Exception:
                    restore_errors.append(_USE_CASCADING)
            # The setup file serves this post only: a later post without OpenSpindle never reads a
            # setup that has changed since.
            if sidecar_setup is not None:
                try:
                    sidecar_setup.unlink(missing_ok=True)
                except OSError:
                    _log("Could not remove the setup for the post: " + traceback.format_exc())
            for parameter, value in reversed(overrides):
                try:
                    parameter.value.value = value
                except Exception:
                    restore_errors.append(parameter.name)
            if restore_errors:
                raise RuntimeError(
                    "Could not restore NC program settings: " + ", ".join(restore_errors)
                    + ". Review the NC program settings in Fusion before posting again."
                )

        files = [
            path for path in Path(directory).rglob("*")
            if path.is_file() and path.suffix.lower() != ".log" and path.name != _SETUP_FILE
        ]
        programs = [path for path in files if path.suffix.lower() in NC_EXTENSIONS]
        if not programs:
            raise ValueError(
                "The post wrote no NC file. Choose a post that outputs .nc, .cnc, .gcode, .tap, or .ngc files."
            )
        path = programs[0]
        if len(programs) > 1:
            # Split despite the setting: the whole program, if the post writes it at all, is
            # the file named after the NC program; the others are its parts.
            named = [
                item for item in programs
                if item.name.lower() == (stem + extension).lower()
            ]
            if not named:
                raise ValueError(_SPLIT_OUTPUT)
            path = named[0]
        if path.is_symlink() or not path.resolve().is_relative_to(Path(directory).resolve()):
            raise ValueError("The posted NC file must be inside the temporary export folder.")
        with path.open("rb") as output:
            encoded = output.read(MAX_PROGRAM_BYTES + 1)
        if len(encoded) > MAX_PROGRAM_BYTES:
            raise ValueError("The posted NC program exceeds 10 MiB.")
        try:
            contents = encoded.decode("utf-8", errors="strict")
        except UnicodeDecodeError as error:
            raise ValueError("The post must produce UTF-8 or ASCII NC text.") from error
        if not contents.strip() or "\x00" in contents:
            raise ValueError("The posted NC program is empty or contains NUL bytes.")
        # What the program tells OpenSpindle of its setup, as the post wrote it.
        markers = [line.strip() for line in contents.splitlines() if line.startswith(";@OPENSPINDLE")]
        _log("Program markers: " + (" ".join(markers[:40])[:4000] or "none"))
        # Other files beside it are its parts or subprograms: it must hold the whole program.
        if len(files) > 1 and not _whole_program(contents):
            raise ValueError(_SPLIT_OUTPUT)
        # What OpenSpindle's cascading post wrote of the setup, which the app reads as if it
        # ended the NC.
        sidecar = _read_sidecar(sidecar_folder, post_name, posted_since) if sidecar_folder else None
        if sidecar is None and not markers:
            # Neither the NC nor a sidecar says what the setup is: it would come without its
            # stock, fixtures and work origin.
            _log("No sidecar and no markers: " + program_name, adsk.core.LogLevels.WarningLogLevel)
            raise ValueError(
                "No cascading post is chosen, so the stock, fixtures and work origin would not come "
                "with the NC. In Fusion, choose OpenSpindle as the NC program's cascading post."
            )
        if sidecar is None:
            _log("No sidecar: choose OpenSpindle as this NC program's cascading post to send its setup.")
        else:
            sidecar_markers = [line.strip() for line in sidecar.splitlines() if line.startswith(";@OPENSPINDLE")]
            _log("Sidecar markers: " + (" ".join(sidecar_markers[:40])[:4000] or "none"))
        posted = {
            "id": program_id,
            "name": program_name,
            "documentName": document_name,
            **_program_reference(document, program),
            "setupId": _program_reference(document, setup)["operationId"],
            "setupName": _display_name(setup.name, "Setup"),
            "fileName": stem + path.suffix.lower(),
            "contents": contents,
        }
        if sidecar is not None:
            posted["sidecar"] = sidecar
        return posted


def _wcs_frame(setup):
    # The setup's WCS in the design: its origin in millimetres, as Fusion gives it, and its X, Y
    # and Z axes as unit vectors.
    origin, x_axis, y_axis, z_axis = setup.workCoordinateSystem.getAsCoordinateSystem()
    axes = [axis.asArray() for axis in (x_axis, y_axis, z_axis)]
    lengths = [sum(value * value for value in axis) ** 0.5 or 1.0 for axis in axes]
    return list(origin.asArray()), [[value / length for value in axis] for axis, length in zip(axes, lengths)]


def _wcs(setup):
    # The setup's WCS as a function from a design point in centimetres to WCS millimetres, and
    # one turning a design direction into the WCS. Fusion gives the WCS's origin in
    # millimetres, the design's geometry in centimetres.
    o, axes = _wcs_frame(setup)

    def point(x, y, z):
        d = (x * _CM_TO_MM - o[0], y * _CM_TO_MM - o[1], z * _CM_TO_MM - o[2])
        return [axis[0] * d[0] + axis[1] * d[1] + axis[2] * d[2] for axis in axes]

    def direction(x, y, z):
        return [axis[0] * x + axis[1] * y + axis[2] * z for axis in axes]

    return point, direction


def _triangles(body):
    # A body's triangles: node coordinates (cm, design), node normals and indices, flat lists.
    mesh_body = adsk.fusion.MeshBody.cast(body)
    if mesh_body:
        mesh = mesh_body.displayMesh
        return mesh.nodeCoordinatesAsDouble, mesh.normalVectorsAsDouble, mesh.triangleNodeIndices
    calculator = body.meshManager.createMeshCalculator()
    calculator.setQuality(adsk.fusion.TriangleMeshQualityOptions.HighQualityTriangleMesh)
    mesh = calculator.calculate()
    return mesh.nodeCoordinatesAsDouble, mesh.normalVectorsAsDouble, mesh.nodeIndices


# The colour properties of Fusion's appearance types, in the order they are looked for: opaque
# (plastics, paints), generic, metal, layered, transparent and glass.
_COLOR_PROPERTIES = (
    "opaque_albedo",
    "generic_diffuse",
    "metal_f0",
    "layered_diffuse",
    "transparent_color",
    "glazing_transmittance_color",
)
# The ends of the other property ids that name a base colour.
_BASE_COLOR_SUFFIXES = ("_color", "_diffuse", "_albedo")


def _appearance(body):
    # The appearance a body shows: the nearest occurrence's override, else the body's own.
    occurrence = getattr(body, "assemblyContext", None)
    while occurrence:
        appearance = getattr(occurrence, "appearance", None)
        if appearance:
            return appearance
        occurrence = getattr(occurrence, "assemblyContext", None)
    return getattr(body, "appearance", None)


def _appearance_color(name, body):
    # The colour of a body's appearance as `[red, green, blue]`, sRGB 0-255, or None. A colour
    # that cannot be read never keeps the model from being sent.
    try:
        return _color_of(_appearance(body))
    except Exception:
        _log(f"Could not read {name}'s appearance: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
    return None


# The appearance sources that mean a face shows an appearance of its own, not its body's.
_FACE_SOURCES = tuple(
    getattr(adsk.core.AppearanceSourceTypes, kind)
    for kind in ("OverrideAppearanceSource", "FaceAppearanceSource")
    if hasattr(adsk.core.AppearanceSourceTypes, kind)
)


def _face_color(name, face):
    # The colour of the appearance a face has of its own (an override on the face), else None:
    # it shows its body's. One that cannot be read is its body's.
    try:
        if getattr(face, "appearanceSourceType", None) not in _FACE_SOURCES:
            return None
        return _color_of(face.appearance)
    except Exception:
        _log(f"Could not read a face's appearance on {name}: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
    return None


def _face_runs(name, body, color):
    # A body whose faces show colours other than its own (`color`) meshed face by face, its
    # triangles grouped by colour: node coordinates (cm, design), node normals and indices, flat
    # lists as `_triangles` gives them, and its runs, `[{"triangles", "color"?}]`, each the next
    # triangles in a face's colour or, without one, the body's. None for a body whose faces all
    # show its colour, a mesh body, or one whose faces could not be meshed.
    if adsk.fusion.MeshBody.cast(body):
        return None
    try:
        faces = body.faces
        shown = [(faces.item(index), _face_color(name, faces.item(index))) for index in range(faces.count)]
        if all(face_color is None or face_color == color for _face, face_color in shown):
            return None
        groups = {}
        for face, face_color in shown:
            key = tuple(face_color) if face_color and face_color != color else None
            calculator = face.meshManager.createMeshCalculator()
            calculator.setQuality(adsk.fusion.TriangleMeshQualityOptions.HighQualityTriangleMesh)
            mesh = calculator.calculate()
            groups.setdefault(key, []).append(
                (mesh.nodeCoordinatesAsDouble, mesh.normalVectorsAsDouble, list(mesh.nodeIndices))
            )
        coordinates, normals, indices, runs = [], [], [], []
        for key, meshes in groups.items():
            triangles = 0
            for face_coordinates, face_normals, face_indices in meshes:
                if len(face_normals) != len(face_coordinates):
                    continue
                base = len(coordinates) // 3
                coordinates.extend(face_coordinates)
                normals.extend(face_normals)
                indices.extend(index + base for index in face_indices)
                triangles += len(face_indices) // 3
            if triangles:
                runs.append({"triangles": triangles, "color": list(key)} if key else {"triangles": triangles})
        return coordinates, normals, indices, runs
    except Exception:
        _log(f"Could not mesh {name} face by face: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
    return None


def _body_mesh(name, body):
    # A body's triangles as `_triangles` gives them, its appearance's colour and, when its faces
    # show colours of their own, its runs of triangles by colour (`_face_runs`), else None.
    color = _appearance_color(name, body)
    faced = _face_runs(name, body, color)
    if faced:
        coordinates, normals, indices, runs = faced
        return coordinates, normals, indices, color, runs
    coordinates, normals, indices = _triangles(body)
    return coordinates, normals, indices, color, None


def _color_of(appearance):
    # The colour of an appearance as `[red, green, blue]`, sRGB 0-255, or None.
    if not appearance:
        return None
    properties = appearance.appearanceProperties
    candidates = [properties.itemById(key) for key in _COLOR_PROPERTIES]
    # Any other colour property that names a base colour, never a tint, reflectance or glow.
    candidates.extend(
        item
        for item in (properties.item(index) for index in range(properties.count))
        if str(getattr(item, "id", "")).endswith(_BASE_COLOR_SUFFIXES)
    )
    for candidate in candidates:
        prop = adsk.core.ColorProperty.cast(candidate)
        value = prop.value if prop else None
        if value:
            return [int(value.red), int(value.green), int(value.blue)]
    return None


def _encoded(kind, values):
    # Little-endian float32 or uint32 values, base64.
    packed = array(kind, values)
    if sys.byteorder != "little":
        packed.byteswap()
    return base64.b64encode(packed.tobytes()).decode("ascii")


def _setup_part_nodes(design, setup):
    # The nodes of a setup's model (`setup.models`) as `_tree_nodes` gives them, each with the
    # bodies of the models it holds ("bodies"): the design's own component, then each occurrence
    # a model is or is in, parents before their children. An occurrence that is one of the models
    # comes whole, its children too, with its solid bodies, the visible ones when it has any; a
    # body that is one comes alone.
    nodes = [{"key": "", "path": [], "placed": None, "component": design.rootComponent,
              "context": _IDENTITY, "parent": None, "bodies": []}]
    by_key = {"": 0}

    def node_of(occurrence):
        # The node of `occurrence` (the root's for None), made after its parent's where there is
        # none yet.
        if occurrence is None:
            return 0
        key = occurrence.fullPathName
        if key in by_key:
            return by_key[key]
        parent = node_of(occurrence.assemblyContext)
        child_id = _display_name(occurrence.name, "Part")
        if any(node["parent"] == parent and node["path"][-1] == child_id for node in nodes[1:]):
            raise ValueError(f"{_display_name(nodes[parent]['component'].name, 'A part')} has two parts named {child_id}.")
        if len(nodes) >= _MAX_TREE_NODES:
            raise ValueError(f"A setup's model has at most {_MAX_TREE_NODES} parts to send.")
        if len(nodes[parent]["path"]) + 1 >= _MAX_TREE_DEPTH:
            raise ValueError(f"A setup's model goes at most {_MAX_TREE_DEPTH} levels deep.")
        nodes.append({"key": key, "path": nodes[parent]["path"] + [child_id], "placed": occurrence,
                      "component": occurrence.component, "context": _frame_of(occurrence.transform2),
                      "parent": parent, "bodies": []})
        by_key[key] = len(nodes) - 1
        return by_key[key]

    def whole(occurrence, shown):
        node = nodes[node_of(occurrence)]
        node["bodies"].extend(body for body in occurrence.bRepBodies if body.isSolid and (body.isVisible or not shown))
        for child in occurrence.childOccurrences:
            whole(child, shown)

    models = setup.models
    for index in range(models.count):
        model = models.item(index)
        occurrence = adsk.fusion.Occurrence.cast(model)
        body = adsk.fusion.MeshBody.cast(model) or adsk.fusion.BRepBody.cast(model)
        if occurrence:
            whole(occurrence, any(body.isVisible for body in _solid_bodies(occurrence)))
        elif body and (adsk.fusion.MeshBody.cast(body) or body.isSolid):
            nodes[node_of(body.assemblyContext)]["bodies"].append(body)
    return nodes


def _setup_part(setup, reply_id, ensure_live):
    # A sent setup's part (POST /v3/sends/<id>/part) as the design has it, in
    # the design's own coordinates (millimetres), the same for every setup of the design: {"id",
    # "name", "wcs" (the setup's WCS frame in the design, which the part is mounted through),
    # "root"}. The root is the design's own component and its nodes the occurrences the setup's
    # models are or are in (`_setup_part_nodes`), each as `_tree_snapshot` sends a node: its
    # component's name, its frame in its parent's, whether it is shown, the bodies of the models
    # it holds meshed in its own frame, its points named os:… and its children. The root is null
    # when the setup has no model.
    document = _application().activeDocument
    design = _design_of(document)
    if design is None:
        _log("Part: the document has no design.")
        return {"id": reply_id, "root": None}
    nodes = _setup_part_nodes(design, setup)
    points = _tree_points(nodes)
    size = 0
    entries = []
    for node in nodes:
        point, direction = _fixture_frame(node["placed"])
        meshed = []
        for body in node["bodies"]:
            ensure_live()
            name = _display_name(body.name, "Model")
            try:
                coordinates, normals, indices, color, runs = _body_mesh(name, body)
            except Exception:
                _log(f"Could not mesh {name}: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
                continue
            count = len(coordinates) // 3
            if count == 0 or len(normals) != len(coordinates) or not indices:
                continue
            size += (len(coordinates) + len(normals) + len(indices)) * 4
            if size > MAX_MODEL_BYTES:
                raise ValueError("The setup's model is too detailed to send to OpenSpindle.")
            positions, turned = [], []
            for i in range(count):
                positions.extend(point(*coordinates[3 * i:3 * i + 3]))
                turned.extend(direction(*normals[3 * i:3 * i + 3]))
            entry = {
                "name": name,
                "positions": _encoded("f", positions),
                "normals": _encoded("f", turned),
                "indices": _encoded("I", indices),
            }
            if color:
                entry["color"] = color
            if runs:
                entry["runs"] = runs
            meshed.append(entry)
        record = {
            "name": _display_name(node["component"].name, "Part"),
            "frame": _node_frame(nodes, node),
            "visible": _node_visible(node),
            "bodies": meshed,
            "points": points.get(node["key"], []),
            "children": [],
        }
        if node["parent"] is not None:
            record = dict({"id": node["path"][-1]}, **record)
        entries.append(record)
    if not any(entry["bodies"] for entry in entries):
        _log("Part: the setup has no model to send.")
        return {"id": reply_id, "root": None}
    for node, entry in zip(nodes, entries):
        if node["parent"] is not None:
            entries[node["parent"]]["children"].append(entry)
    _log(f"Part: {len(nodes)} nodes, {size} bytes in the design's coordinates")
    return {
        "id": reply_id,
        "name": _fixture_default_name(document, None),
        "wcs": _frame_json(_wcs_frame(setup)),
        "root": entries[0],
    }


def _cam_of(document):
    # The document's CAM product, without creating one it lacks.
    for product in document.products:
        cam = adsk.cam.CAM.cast(product)
        if cam is not None:
            return cam
    return None


def _design_of(document):
    for product in document.products:
        design = adsk.fusion.Design.cast(product)
        if design is not None:
            return design
    return None


def _linked_project(document):
    # The OpenSpindle project the document's setups were last sent to, as it keeps it.
    try:
        design = _design_of(document)
        attribute = design.attributes.itemByName(_LINK_GROUP, _LINK_NAME) if design else None
        path = attribute.value if attribute else None
    except Exception:
        return None
    return path if isinstance(path, str) and 0 < len(path) <= MAX_PROJECT_PATH else None


def _is_z1_post(configuration):
    # Makera's Z1 posts, OpenSpindle's included, by their vendor or description.
    try:
        words = " ".join(str(value or "") for value in (configuration.vendor, configuration.description)).lower()
    except Exception:
        return False
    return "makera" in words or "z1" in words


def _z1_post(cam):
    # The post a setup is sent with: the Z1 post an NC program of its document uses (with that
    # program, whose post settings and cascading post it takes), else one in the local post
    # library. Of the document's, one with a cascading post chosen comes first, and the user's
    # own before those made by tool: a program without one would leave the setup out of the post.
    candidates = []
    for index in range(cam.ncPrograms.count):
        program = cam.ncPrograms.item(index)
        try:
            configuration = program.postConfiguration if program and program.isValid else None
        except Exception:
            configuration = None
        if configuration is None or not _is_z1_post(configuration):
            continue
        chosen = bool(_parameter_text(program.parameters, _CASCADING_POST))
        try:
            made = program.attributes.itemByName(_TOOL_PROGRAMS_GROUP, _TOOL_PROGRAMS_NAME) is not None
        except Exception:
            made = False
        candidates.append((not chosen, made, index, configuration, program))
    if candidates:
        _no_post, _made, _index, configuration, program = min(candidates, key=lambda item: item[:3])
        if _no_post:
            _log("Send: no Z1 NC program of this document has a cascading post chosen", adsk.core.LogLevels.WarningLogLevel)
        return configuration, program
    try:
        library = adsk.cam.CAMManager.get().libraryManager.postLibrary
        query = library.createQuery(adsk.cam.LibraryLocations.LocalLibraryLocation)
        for configuration in query.execute():
            if _is_z1_post(configuration):
                return configuration, None
    except Exception:
        _log("Send: the local post library could not be searched: " + traceback.format_exc())
    raise ValueError(
        "OpenSpindle could not find the Makera Z1 post. Add an NC program with the Z1 post to this "
        "document once, then send the setup again."
    )


def _copy_post_parameters(source, program):
    # The source program's post settings on the temporary one, as far as they carry over.
    if source is None:
        return
    try:
        values = source.postParameters
        target = program.postParameters
        for index in range(values.count):
            value = values.item(index)
            setting = target.itemByName(value.name)
            if setting is not None:
                try:
                    setting.value.value = value.value.value
                except Exception:
                    pass
        program.updatePostParameters(target)
    except Exception:
        _log("Send: post settings were not copied: " + traceback.format_exc())


def _is_suppressed(entry):
    try:
        return bool(getattr(entry, "isSuppressed", False))
    except Exception:
        return False


def _tool_number(operation):
    # The number of the tool an operation cuts with; None for one without a tool (such as a
    # manual NC operation), or whose tool cannot be read.
    try:
        tool = operation.tool
        parameter = tool.parameters.itemByName("tool_number") if tool is not None else None
        return int(parameter.value.value) if parameter is not None else None
    except Exception:
        return None


_TOOL_KEY_PARAMETERS = (
    "tool_number", "tool_type", "tool_description", "tool_diameter", "tool_cornerRadius",
    "tool_fluteLength", "tool_bodyLength", "tool_taperAngle", "tool_productId", "tool_vendor",
)


def _tool_key(operation):
    # What tells the tool an operation cuts with from another: its number and what it is, as two
    # different tools can have one number (Fusion then posts neither in one program). None for an
    # operation without a tool, or whose tool cannot be read.
    try:
        tool = operation.tool
        if tool is None:
            return None
        # The tool as Fusion writes it out: two tools alike in number and size can still be two
        # tools to Fusion, which then posts them as a tool change.
        try:
            return ("json", tool.toJson())
        except Exception:
            pass
        values = []
        for name in _TOOL_KEY_PARAMETERS:
            parameter = tool.parameters.itemByName(name)
            values.append(None if parameter is None else str(parameter.value.value))
        return tuple(values) if any(value is not None for value in values) else None
    except Exception:
        return None


def _posted_units(children):
    # What of a setup (or a folder of it) is posted, in its order, each with the tools it cuts
    # with (`_tool_key`): its operations, a folder's opened, a pattern whole; suppressed ones
    # left out.
    units = []
    for index in range(children.count):
        entry = children.item(index)
        if entry is None or _is_suppressed(entry):
            continue
        folder = adsk.cam.CAMFolder.cast(entry)
        if folder is not None:
            units.extend(_posted_units(folder.children))
            continue
        pattern = adsk.cam.CAMPattern.cast(entry)
        if pattern is not None:
            inside = getattr(pattern, "allOperations", None) or getattr(pattern, "children", None)
            operations = [inside.item(i) for i in range(inside.count)] if inside is not None else []
            tools = {_tool_key(operation) for operation in operations} - {None}
            units.append((pattern, tools))
            continue
        operation = adsk.cam.Operation.cast(entry)
        if operation is not None:
            units.append((operation, {_tool_key(operation)} - {None}))
    return units


def _tool_runs(setup):
    # The setup's posted operations (`_posted_units`) in runs of consecutive ones that cut with
    # one tool, each a list: what Fusion for Personal Use posts as one NC program, as it posts no
    # tool change. An operation without a tool goes with the run it is in. One run, the setup
    # itself, where the setup changes tools nowhere or its operations cannot be read.
    try:
        units = _posted_units(setup.children)
    except Exception:
        _log(f"Send: the operations of {setup.name} could not be read: {traceback.format_exc()}")
        return [[setup]]
    runs, tools = [], None
    for unit, cuts in units:
        if runs and (not cuts or (len(cuts) == 1 and tools in (None, cuts))):
            runs[-1].append(unit)
            tools = cuts or tools
            continue
        runs.append([unit])
        tools = cuts or None
    return runs if len(runs) > 1 else [[setup]]


def _send_runs(setup):
    # What Send posts of a setup, each as an NC program: the setup whole where it changes tools
    # nowhere, else each operation (a pattern whole) on its own, which Fusion for Personal Use
    # always posts as none changes tools.
    if len(_tool_runs(setup)) == 1:
        return [[setup]]
    try:
        return [[unit] for unit, _tools in _posted_units(setup.children)]
    except Exception:
        _log(f"Send: the operations of {setup.name} could not be read: {traceback.format_exc()}")
        return [[setup]]


def _nc_file_name(stem, suffix):
    # A file name the app takes for a posted program: `stem` without the characters a file name
    # cannot have, and `suffix`.
    safe = re.sub(r'[/\\:<>"|?*\x00-\x1f\x7f]', "_", stem).strip().lstrip(".").strip()[:180]
    return (safe or "program") + suffix


def _send_post(document, setup, run, runs, send_id, ensure_live):
    # A setup posted with the Z1 post, through an NC program made for it and removed again, which
    # OpenSpindle splits by toolpath. A setup that changes tools is posted as one NC program per
    # operation (`_send_runs`): `run` of its `runs` (None: the whole setup).
    # Each is named and identified as the setup, with the setup's post settings, its cascading
    # post and its setup file, so OpenSpindle makes one plate of them.
    if not setup.isValid:
        raise BridgeError(410, "The sent setup was deleted. Send it to OpenSpindle again.")
    cam = _cam_of(document)
    if cam is None:
        raise BridgeError(410, "The sent setup's document has no manufacturing data.")
    setup_name = _display_name(setup.name, "Setup")
    operations = [setup]
    if run is not None:
        found = _send_runs(setup)
        if len(found) != runs:
            raise BridgeError(410, f"{setup_name} changed since it was sent. Send it to OpenSpindle again.")
        operations = found[run]
        if not all(item.isValid for item in operations):
            raise BridgeError(410, f"{setup_name} changed since it was sent. Send it to OpenSpindle again.")
    configuration, source = _z1_post(cam)
    program_input = cam.ncPrograms.createInput()
    program_input.displayName = "OpenSpindle: " + setup_name + (f" ({run + 1} of {runs})" if run is not None else "")
    program_input.operations = operations
    program = cam.ncPrograms.add(program_input)
    try:
        program.postConfiguration = configuration
        # The posted file, and so the operations made of it, named after the setup.
        file_parameter = program.parameters.itemByName("nc_program_filename")
        if file_parameter:
            file_parameter.value.value = setup_name
        _copy_post_parameters(source, program)
        _copy_cascading(source, program)
        posted = _post_snapshot(document, program, send_id, ensure_live)
    finally:
        try:
            if program.isValid:
                program.deleteMe()
        except Exception:
            _log("Send: the temporary NC program could not be removed: " + traceback.format_exc())
    posted["name"] = setup_name
    posted["operationId"] = _program_reference(document, setup)["operationId"]
    # The operations it posted, in their order, with their speeds and feedrates.
    posted["operations"] = [_operation_feeds(operation) for operation in _posted_operations(operations)]
    # A run of one operation is one toolpath, which OpenSpindle takes whole: named after it too.
    lone = adsk.cam.Operation.cast(operations[0]) if run is not None and len(operations) == 1 else None
    if lone is not None:
        suffix = os.path.splitext(posted["fileName"])[1]
        posted["fileName"] = _nc_file_name(f"{setup_name} · {_display_name(lone.name, 'Operation')}", suffix)
    if run is not None:
        _log(f"Send: posted {setup_name}, {run + 1} of {runs} by tool, {len(operations)} operations")
    return posted


def _tool_programs(cam, setup):
    # The NC programs made of `setup` by tool before (`_create_tool_programs`), which keep its id.
    setup_id = str(setup.operationId)
    found = []
    for index in range(cam.ncPrograms.count):
        program = cam.ncPrograms.item(index)
        try:
            attribute = (
                program.attributes.itemByName(_TOOL_PROGRAMS_GROUP, _TOOL_PROGRAMS_NAME)
                if program is not None and program.isValid else None
            )
        except Exception:
            attribute = None
        if attribute is not None and attribute.value == setup_id:
            found.append(program)
    return found


def _copy_program_settings(source, program):
    # Where the source program posts to and what it does after, on a program made by tool.
    if source is None:
        return
    for name in _TOOL_PROGRAM_SETTINGS:
        try:
            value = source.parameters.itemByName(name)
            setting = program.parameters.itemByName(name)
            if value is not None and setting is not None:
                setting.value.value = value.value.value
        except Exception:
            _log(f"NC programs by tool: {name} was not copied: {traceback.format_exc()}")


def _create_tool_programs(document, setup):
    # One NC program of `setup` per run of operations with one tool (`_tool_runs`), which Fusion
    # for Personal Use posts as it posts no tool change, in the setup's order. Each has the Z1 post
    # and the settings of the document's Z1 NC program (`_z1_post`: its post settings, cascading
    # post and output folder), is named after the setup, its tool and its place, and keeps the
    # setup's id: the programs made of the setup before are replaced, the user's own left alone.
    # Returns how many it made.
    cam = _cam_of(document)
    if cam is None:
        raise ValueError("This document has no manufacturing data.")
    setup_name = _display_name(setup.name, "Setup")
    earlier = _tool_programs(cam, setup)
    configuration, source = _z1_post(cam)
    runs = _tool_runs(setup)
    made = []
    try:
        for index, run in enumerate(runs):
            tools = sorted({_tool_number(operation) for operation in _posted_operations(run)} - {None})
            name = f"{setup_name} · " + (", ".join(f"T{tool}" for tool in tools) or "no tool")
            if len(runs) > 1:
                name += f" ({index + 1} of {len(runs)})"
            program_input = cam.ncPrograms.createInput()
            program_input.displayName = name
            program_input.operations = run
            program = cam.ncPrograms.add(program_input)
            made.append(program)
            program.postConfiguration = configuration
            # The posted file, and the program name the posts write and name a sidecar after.
            for parameter_name in ("nc_program_filename", "nc_program_name"):
                parameter = program.parameters.itemByName(parameter_name)
                if parameter:
                    parameter.value.value = _file_safe(name, "program")
            _copy_program_settings(source, program)
            _copy_post_parameters(source, program)
            _copy_cascading(source, program)
            program.attributes.add(_TOOL_PROGRAMS_GROUP, _TOOL_PROGRAMS_NAME, str(setup.operationId))
    except Exception:
        for program in made:
            try:
                if program.isValid:
                    program.deleteMe()
            except Exception:
                _log("NC programs by tool: a new program could not be removed: " + traceback.format_exc())
        raise
    for program in earlier:
        if program.isValid and not program.deleteMe():
            _log(f"NC programs by tool: {program.name} could not be replaced.", adsk.core.LogLevels.WarningLogLevel)
    _log(f"NC programs by tool: {len(made)} of {setup_name}, {len(earlier)} replaced")
    return len(made)


def _link_project(document, path):
    # Keeps the project the setup went to in its document: the next send opens or updates it.
    design = _design_of(document)
    if design is None:
        raise BridgeError(410, "The sent setup's document has no design to keep the project in.")
    if not path.lower().endswith(".stpnc") or not os.path.isabs(path):
        raise ValueError("OpenSpindle must link a saved project file.")
    design.attributes.add(_LINK_GROUP, _LINK_NAME, path)
    _log("Send: linked to the OpenSpindle project " + os.path.basename(path))
    return {}


def _send_unanswered(send_id):
    # No OpenSpindle asked for the send soon: none is running, or none is connected.
    sent = _sends.get(send_id)
    fixture = _fixture_sends.get(send_id)
    setups = []
    for setup, _run, _runs in sent[1] if sent is not None else []:
        if all(setup != other for other in setups):
            setups.append(setup)
    if fixture is not None:
        name = "the fixture " + fixture[2]
    elif len(setups) > 1:
        name = f"the {len(setups)} setups"
    elif setups and setups[0].isValid:
        name = _display_name(setups[0].name, "the setup")
    else:
        name = "the setup"
    _log("Send: no OpenSpindle asked for " + name)
    _show_error(
        "Open OpenSpindle on this computer and connect it to Autodesk Fusion to take " + name + ". "
        "The send waits for two minutes."
    )


def _selected_setups(entities):
    # The setups among what is selected, in the order selected: a setup, or the setup an
    # operation is in. An entity Fusion cannot say the setup of is none.
    setups = []
    for entity in entities:
        try:
            setup = adsk.cam.Setup.cast(entity)
            if setup is None:
                setup = _parent_setup(entity)
            if setup is not None and setup.isValid and all(setup != other for other in setups):
                setups.append(setup)
        except Exception:
            _log("Send: a selected item's setup could not be read: " + traceback.format_exc())
    return setups


def _document_setups(document):
    # The document's setups with toolpaths to post, in the CAM browser's order; suppressed ones
    # left out.
    cam = _cam_of(document) if document is not None else None
    if cam is None:
        return []
    setups = []
    for index in range(cam.setups.count):
        setup = cam.setups.item(index)
        try:
            if setup is None or not setup.isValid or getattr(setup, "isSuppressed", False):
                continue
            if setup.allOperations.count == 0:
                continue
        except Exception:
            continue
        setups.append(setup)
    return setups


def _send_setups(document, setups):
    # Hands the setups of `document` to OpenSpindle as one send (each a plate of the same
    # project): a send it asks for, announced to a running app; when none asks soon, the user is
    # told to open it. What it refuses raises a BridgeError, which Send shows and a request from
    # OpenSpindle answers with.
    if not setups:
        raise BridgeError(422, "This document has no setup with toolpaths to send to OpenSpindle.")
    if _bridge is None:
        raise BridgeError(503, "OpenSpindle Bridge is not running.")
    # Each setup's NC programs: one, or one per operation for a setup that changes tools
    # (`_send_runs`), as Fusion for Personal Use posts no tool change. Each is an
    # entry of the send, (setup, run, runs), named and identified as its setup: OpenSpindle makes
    # one plate of a setup's.
    entries = []
    for setup in setups:
        found = _send_runs(setup)
        runs = len(found)
        if runs > 1:
            _log(f"Send: {_display_name(setup.name, 'Setup')} posts as {runs} NC programs, one per operation")
        entries.extend([(setup, None, 1)] if runs == 1 else [(setup, run, runs) for run in range(runs)])
    if len(entries) > MAX_SEND_SETUPS:
        raise BridgeError(
            422,
            f"OpenSpindle takes at most {MAX_SEND_SETUPS} NC programs at once, one per setup or one per "
            "tool of a setup that changes tools: select fewer setups in Fusion and send them.",
        )
    references = [_program_reference(document, setup) for setup in setups]
    names = [_display_name(setup.name, "Setup") for setup in setups]
    several = len(setups) > 1
    info = {
        "setupName": f"{len(setups)} setups" if several else names[0],
        "documentName": _display_name(document.name, "Untitled"),
        "documentId": references[0]["documentId"],
        "setupId": None if several else references[0]["operationId"],
        "project": _linked_project(document),
    }
    # Only a send of several programs says them: an app older than it reads a send of one as
    # before.
    if len(entries) > 1:
        info["setups"] = [
            {
                "name": _display_name(setup.name, "Setup"),
                "setupId": _program_reference(document, setup)["operationId"],
            }
            for setup, _run, _runs in entries
        ]
    send_id = _bridge.begin_send(info)
    _sends[send_id] = (document, entries)
    while len(_sends) > 4:
        _sends.pop(next(iter(_sends)))
    _log("Send: " + (", ".join(names) if several else names[0]) + " of " + info["documentName"]
         + (" to its linked project" if info["project"] else " to a new project"))
    threading.Thread(target=_bridge.watch_send, args=(send_id,), name="OpenSpindleSend", daemon=True).start()


# Send Fixture to OpenSpindle: a design (or one occurrence of it) as a fixture of OpenSpindle's
# library. Its parts are the components it is made of, each meshed in its own component's frame
# (`_fixture_frame` of its occurrence), in millimetres; the fixture's frame is the design's, or
# an occurrence's own component's wherever it stands in the design (`_tree_snapshot`). Its attach
# points are the construction and sketch points named "os:…", each in the frame of the part that
# holds it.
_POINT_PREFIX = "os:"
_MAX_FIXTURE_POINTS = 64
_MAX_FIXTURE_DECALS = 8
# The largest decal picture sent, bytes of its file.
_MAX_DECAL_BYTES = 8 * 1024 * 1024
_FIXTURE_TOOLTIP = (
    "Send the active design, or the selected occurrence, to OpenSpindle's fixture library: each "
    "occurrence is a part, Fusion's joints between them say how parts slide or turn, and points "
    "named os:<name> are its attach points.\n\n"
    "Name a construction point os:<name>, such as os:pin-front, os:fixed-jaw or os:floor. Fusion "
    "gives sketch points no names, so a sketch named os:<name> names its lone points (not on a "
    "line or curve; project a vertex or a hole's centre to mark it): one point takes the sketch's "
    "name, several are numbered os:<name>-1, os:<name>-2 in the order they were drawn."
)


def _unversioned(name):
    # A document's name without the version Fusion shows after it: "Vise" for "Vise v3".
    return re.sub(r"\s+v\d+$", "", name, flags=re.IGNORECASE)


def _fixture_default_name(document, occurrence):
    if occurrence is not None:
        return _display_name(occurrence.component.name, "Fixture")
    try:
        name = document.dataFile.name if document.isSaved and document.dataFile else document.name
    except Exception:
        name = document.name
    return _display_name(_unversioned(str(name)), "Fixture")


def _in_millimetres(x, y, z):
    # A design point (centimetres, Fusion's API unit) in millimetres.
    return [x * _CM_TO_MM, y * _CM_TO_MM, z * _CM_TO_MM]


def _as_given(x, y, z):
    # A direction as it is.
    return [x, y, z]


def _fixture_frame(occurrence):
    # Design points (cm) as millimetres, and design directions, in the frame of what is sent as
    # it is authored: the design's, or for an occurrence its own component's, where it stands in
    # the design undone (`transform2`, its place in the design, inverted). Nothing is turned or
    # moved besides: the fixture's frame is its component's, whichever way the design is up and
    # wherever its origin is. A fixture is the same wherever its occurrence stands (a manufacture
    # model's copy of a vise): a setup that holds it says where (`_setup_fixture_tree`).
    point, direction = _in_millimetres, _as_given
    if occurrence is None:
        return point, direction
    undone = occurrence.transform2.copy()
    if not undone.invert():
        raise ValueError("Fusion could not undo where the occurrence stands in the design. Send the fixture from its own design.")
    back, back_along = _moved(undone)
    return (lambda x, y, z: point(*back(x, y, z))), (lambda x, y, z: direction(*back_along(x, y, z)))


def _point_owners(design, occurrence):
    # Every component of the fixture with the occurrence it is placed by (None: the root's own),
    # so its points come in the design's coordinates.
    start = occurrence.component if occurrence is not None else design.rootComponent
    found = []
    pending = [(start, occurrence)]
    while pending:
        component, placed = pending.pop()
        found.append((component, placed))
        children = placed.childOccurrences if placed is not None else component.occurrences
        for index in reversed(range(children.count)):
            child = children.item(index)
            if child is not None:
                pending.append((child.component, child))
    return found


def _in_context(entity, placed):
    # An entity of a component as it is in the design (its proxy), placed by `placed`. Fusion can
    # hand over an entity that is a proxy already (a joint's occurrences in a manufacture model):
    # its native entity is the one placed.
    if placed is None:
        return entity
    native = getattr(entity, "nativeObject", None) or entity
    return native.createForAssemblyContext(placed)


def _lone_sketch_points(sketch):
    # A sketch's points on no line or curve, its origin left out.
    points = []
    origin = sketch.originPoint
    for index in range(sketch.sketchPoints.count):
        point = sketch.sketchPoints.item(index)
        if point is None or point == origin:
            continue
        connected = point.connectedEntities
        if connected is not None and connected.count > 0:
            continue
        points.append(point)
    return points


def _joints(design, occurrence):
    # Every joint of the fixture's components, as-built ones too, with the occurrence its
    # component is placed by (None: the design's root). The joints are read where they are made:
    # Fusion refuses a joint's proxy in a referenced design of a manufacture model.
    found = []
    for component, placed in _point_owners(design, occurrence):
        for name in ("joints", "asBuiltJoints"):
            try:
                found.extend((joint, placed) for joint in getattr(component, name))
            except Exception:
                _log(f"Fixture: the {name} of {component.name} could not be read: {traceback.format_exc()}")
    return found


def _moved_in_context(member, placed, in_context):
    # How far a joint's occurrence (None: its component's own) is, in the design (centimetres),
    # from where its own component has it: where its proxy is, less where its transform in its
    # component puts it once that component is placed by `placed`. A manufacture model can move
    # a part of a referenced design (a vise's jaw closed on the stock) while that design's joint
    # keeps its own value.
    if member is None or placed is None or in_context is None:
        return (0.0, 0.0, 0.0)
    expected = member.transform2.copy()
    expected.transformBy(placed.transform2)
    actual = in_context.transform2.translation.asArray()
    return tuple(actual[i] - value for i, value in enumerate(expected.translation.asArray()))


def _moved(matrix):
    # Points and directions moved by `matrix` (None: as they are), with Fusion's own maths.
    if matrix is None:
        return (lambda x, y, z: (x, y, z)), (lambda x, y, z: (x, y, z))

    def at(x, y, z):
        moved = adsk.core.Point3D.create(x, y, z)
        moved.transformBy(matrix)
        return moved.x, moved.y, moved.z

    def along(x, y, z):
        moved = adsk.core.Vector3D.create(x, y, z)
        moved.transformBy(matrix)
        return moved.x, moved.y, moved.z

    return at, along


def _picture_type(data):
    # A picture's MIME type by its first bytes: PNG or JPEG, else None.
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return "image/png"
    if data[:3] == b"\xff\xd8\xff":
        return "image/jpeg"
    return None


def _decal_picture(decal):
    # A decal's picture file, as Fusion keeps it: (MIME type, bytes), or None. Fusion saves it
    # only to a path that does not exist yet, so into a folder of its own, whatever it names it.
    extension = os.path.splitext(str(getattr(decal, "imageFilename", "") or ""))[1].lower()
    folder = tempfile.mkdtemp(prefix="openspindle-decal-")
    path = os.path.join(folder, "decal" + (extension if extension in (".png", ".jpg", ".jpeg") else ".png"))
    try:
        if not decal.saveImage(path):
            return None
        written = [os.path.join(folder, name) for name in os.listdir(folder)]
        if not written:
            return None
        with open(path if os.path.exists(path) else written[0], "rb") as file:
            data = file.read(_MAX_DECAL_BYTES + 1)
    finally:
        shutil.rmtree(folder, ignore_errors=True)
    if len(data) > _MAX_DECAL_BYTES:
        raise ValueError("A decal's picture is too large to send to OpenSpindle.")
    kind = _picture_type(data)
    return (kind, data) if kind else None


def _native(entity):
    # What a proxy stands for (its native object), or the entity itself.
    native = getattr(entity, "nativeObject", None)
    return native if native is not None else entity


def _token(entity):
    # An entity's token, which is the same for every handle on it.
    try:
        return entity.entityToken
    except Exception:
        return None


def _face_mesh(face):
    # A face's triangles: node coordinates (cm), node normals and indices, flat lists.
    calculator = face.meshManager.createMeshCalculator()
    calculator.setQuality(adsk.fusion.TriangleMeshQualityOptions.HighQualityTriangleMesh)
    mesh = calculator.calculate()
    return mesh.nodeCoordinatesAsDouble, mesh.normalVectorsAsDouble, list(mesh.nodeIndices)


def _fixture_decals(design, occurrence, parts, part_of, frames):
    # The visible decals on the fixture's parts, as {"part", "name", "positions", "normals",
    # "indices", "uvs", "mimeType", "image", "opacity"}. A decal's faces are meshed as the faces
    # of the sent bodies they are (the part's own bodies, as the design has them), so they are
    # where their bodies are, in the part's frame as the bodies are (`frames`, `_fixture_frame`).
    # Where each vertex is in the picture (0…1 across from its left, down from its top) is read
    # from the decal's faces as the decal gives them, in the frame its transform is in: the
    # picture spans that transform's X and Y axes about its origin. The two meshes are of one
    # face, node for node; a face whose meshes differ is left out, and logged.
    found = []
    bodies_of = {part_id: bodies for part_id, _name, bodies, _placed in parts}
    for component, placed in _point_owners(design, occurrence):
        owner = part_of(placed)
        decals = getattr(component, "decals", None)
        if owner is None or decals is None:
            continue
        point, direction = frames[owner]
        # The part's faces by what they stand for: the sent bodies' own faces.
        sent_faces = {}
        for body in bodies_of.get(owner, []):
            for index in range(body.faces.count):
                face = body.faces.item(index)
                token = _token(_native(face))
                if token is not None:
                    sent_faces.setdefault(token, face)
        for index in range(decals.count):
            decal = decals.item(index)
            try:
                if decal is None or not decal.isLightBulbOn:
                    continue
                name = _display_name(decal.name, "Decal")
                origin, x_axis, y_axis, _z = decal.transform.getAsCoordinateSystem()
                o = origin.asArray()
                x, y = x_axis.asArray(), y_axis.asArray()
                x_length2 = sum(value * value for value in x)
                y_length2 = sum(value * value for value in y)
                if not x_length2 or not y_length2:
                    continue
                picture = _decal_picture(decal)
                if picture is None:
                    _log("Fixture: the decal " + name + " has a picture OpenSpindle does not read (PNG or JPEG).")
                    continue
                positions, normals, indices, uvs = [], [], [], []
                for face in decal.faces:
                    sent = sent_faces.get(_token(_native(face)))
                    if sent is None:
                        _log(f"Fixture: a face of the decal {name} is on no sent body of {owner}, so it is left out.")
                        continue
                    own, _own_normals, _own_nodes = _face_mesh(face)
                    coordinates, vectors, nodes = _face_mesh(sent)
                    if len(own) != len(coordinates):
                        _log(f"Fixture: a face of the decal {name} meshes differently as the decal and as its body, so it is left out.")
                        continue
                    base = len(positions) // 3
                    for i in range(len(coordinates) // 3):
                        positions.extend(point(*coordinates[3 * i:3 * i + 3]))
                        normals.extend(direction(*vectors[3 * i:3 * i + 3]))
                        offset = [own[3 * i + k] - o[k] for k in range(3)]
                        uvs.append(sum(offset[k] * x[k] for k in range(3)) / x_length2 + 0.5)
                        uvs.append(0.5 - sum(offset[k] * y[k] for k in range(3)) / y_length2)
                    indices.extend(base + node for node in nodes)
                if not indices:
                    continue
                kind, data = picture
                _log(
                    f"Fixture: decal {name} on {owner}, {len(decal.faces)} faces, "
                    f"{x_length2 ** 0.5 * 10:.2f} x {y_length2 ** 0.5 * 10:.2f} mm, {kind} {len(data)} bytes, "
                    f"opacity {decal.opacity}"
                )
                found.append({
                    "part": owner,
                    "name": name,
                    "positions": _encoded("f", positions),
                    "normals": _encoded("f", normals),
                    "indices": _encoded("I", indices),
                    "uvs": _encoded("f", uvs),
                    "mimeType": kind,
                    "image": base64.b64encode(data).decode("ascii"),
                    "opacity": max(0.0, min(1.0, float(decal.opacity))),
                })
            except ValueError:
                raise
            except Exception:
                _log("Fixture: a decal could not be read: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)
            if len(found) >= _MAX_FIXTURE_DECALS:
                return found
    return found


# A design as a tree of nodes: Send fixture's design (`_tree_snapshot`) and the fixtures of a
# setup (`_setup_tree`). Each occurrence is a node: its id (its name, unique among
# its siblings), its frame in its parent's as the design has it now, its own visible solid bodies
# and its points named os:… in its own frame, and the nodes below it. A node that is not shown
# stays in the tree, without bodies. Fusion's joints go with it, each between two nodes by their
# paths from the root. A frame is {"origin" in millimetres, "axes": its X, Y and Z unit vectors}.
_MAX_TREE_NODES = 64
_MAX_TREE_DEPTH = 16
_MAX_TREE_JOINTS = 32
_IDENTITY = ([0.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
_HALF_TURN = 3.141592653589793
# How far from a half turn the arc of a slot's end may be, in radians.
_SLOT_END_TOLERANCE = 0.02


def _frame_json(frame, scale=1.0):
    # A frame as the tree sends it; `scale` takes its origin to millimetres. (+ 0.0: no minus zero.)
    return {
        "origin": [round(value * scale, 6) + 0.0 for value in frame[0]],
        "axes": [[round(value, 9) + 0.0 for value in axis] for axis in frame[1]],
    }


def _tree_nodes(design, occurrence):
    # The nodes of what is sent (the occurrence, else the design's own component), parents before
    # their children, each {"key" (its occurrence's path in the design; "" for the design's own
    # component), "path" (the ids from the root; none for it), "placed" (its occurrence; None for the
    # design's own component), "component", "context" (its frame in the design now, in centimetres)
    # and "parent" (the index of its parent)}.
    if occurrence is not None:
        root = {"key": occurrence.fullPathName, "placed": occurrence, "component": occurrence.component,
                "context": _frame_of(occurrence.transform2)}
    else:
        root = {"key": "", "placed": None, "component": design.rootComponent, "context": _IDENTITY}
    nodes = [dict(root, path=[], parent=None)]
    index = 0
    while index < len(nodes):
        node = nodes[index]
        placed = node["placed"]
        children = placed.childOccurrences if placed is not None else node["component"].occurrences
        if children.count and len(node["path"]) + 1 >= _MAX_TREE_DEPTH:
            raise ValueError(f"A design goes at most {_MAX_TREE_DEPTH} levels deep. Send a smaller assembly.")
        taken = set()
        for number in range(children.count):
            child = children.item(number)
            if child is None:
                continue
            child_id = _display_name(child.name, "Part")
            if child_id in taken:
                raise ValueError(f"{_display_name(node['component'].name, 'A part')} has two parts named {child_id}.")
            taken.add(child_id)
            if len(nodes) >= _MAX_TREE_NODES:
                raise ValueError(f"A design has at most {_MAX_TREE_NODES} parts to send. Send a smaller assembly.")
            nodes.append({
                "key": child.fullPathName,
                "path": node["path"] + [child_id],
                "placed": child,
                "component": child.component,
                "context": _frame_of(child.transform2),
                "parent": index,
            })
        index += 1
    return nodes


def _node_frame(nodes, node):
    # A node's frame in its parent's now, in millimetres; the root's is the identity.
    if node["parent"] is None:
        return _frame_json(_IDENTITY)
    parent = nodes[node["parent"]]
    return _frame_json(_frame_compose(_frame_inverse(parent["context"]), node["context"]), _CM_TO_MM)


def _node_visible(node):
    return node["placed"] is None or bool(node["placed"].isVisible)


def _node_bodies(node):
    # The node's own visible solid bodies; none for a node that is not shown.
    if not _node_visible(node):
        return []
    placed = node["placed"]
    bodies = placed.bRepBodies if placed is not None else node["component"].bRepBodies
    return [body for body in bodies if body.isSolid and body.isVisible]


def _unit(vector):
    length = sum(value * value for value in vector) ** 0.5
    return [value / length for value in vector] if length > 1e-9 else None


def _dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def _face_normal(face):
    # A face's normal out of its body, a unit vector in its component's frame; None when Fusion
    # gives none.
    ok, normal = face.evaluator.getNormalAtPoint(face.pointOnFace)
    return _unit(normal.asArray()) if ok else None


def _cylinder_feature(face):
    # What a cylindrical face is, as (feature, axis, source): "pin" for a whole cylinder with its
    # body inside, "hole" for one with its body outside, "slot" for the half of one with its body
    # outside (a slot's end), else None; its unit axis in its component's frame, out of the body
    # where the planar faces at its ends all say so ("planarFaceNormal"), else as Fusion gives the
    # cylinder's ("cylinderAxis"). All None for any other face.
    cylinder = adsk.core.Cylinder.cast(face.geometry)
    axis = _unit(cylinder.axis.asArray()) if cylinder is not None else None
    normal = _face_normal(face) if axis is not None else None
    if normal is None:
        return None, None, None
    at, origin = face.pointOnFace.asArray(), cylinder.origin.asArray()
    along = _dot([at[i] - origin[i] for i in range(3)], axis)
    outward = _dot(normal, [at[i] - origin[i] - along * axis[i] for i in range(3)])
    edges = [face.edges.item(index) for index in range(face.edges.count)]
    whole = any(adsk.core.Circle3D.cast(edge.geometry) is not None for edge in edges)
    arcs = [adsk.core.Arc3D.cast(edge.geometry) for edge in edges]
    half = not whole and any(
        arc is not None and abs(abs(arc.endAngle - arc.startAngle) - _HALF_TURN) < _SLOT_END_TOLERANCE
        for arc in arcs
    )
    feature = None
    if outward > 1e-9 and whole:
        feature = "pin"
    elif outward < -1e-9:
        feature = "hole" if whole else "slot" if half else None
    ends = set()
    for edge in edges:
        for index in range(edge.faces.count):
            other = edge.faces.item(index)
            if other == face or adsk.core.Plane.cast(other.geometry) is None:
                continue
            across = _face_normal(other)
            if across is not None and abs(_dot(across, axis)) > 0.99:
                ends.add(1 if _dot(across, axis) > 0 else -1)
    if len(ends) == 1:
        sign = ends.pop()
        return feature, [value * sign for value in axis], "planarFaceNormal"
    return feature, axis, "cylinderAxis"


def _entity_geometry(entity):
    # What the geometry a named point was made of says of it, as the fields of its entry: its
    # "feature" ("hole", "pin" or "slot") from the cylinder it is the centre of, and its "axis", a
    # unit vector in the component's frame, with its "axisSource" ("planarFaceNormal" or
    # "cylinderAxis"): the normal of the planar face a circular edge is on, a cylindrical face's
    # axis, a planar face's normal. Nothing for a point made of any other geometry, never from a name.
    entity = _native(entity)
    edge = adsk.fusion.BRepEdge.cast(entity)
    face = adsk.fusion.BRepFace.cast(entity)
    faces = [edge.faces.item(index) for index in range(edge.faces.count)] if edge is not None else [face]
    found = {}
    planar = None
    for item in faces:
        if item is None:
            continue
        if adsk.core.Plane.cast(item.geometry) is not None:
            planar = planar or _face_normal(item)
            continue
        feature, axis, source = _cylinder_feature(item)
        if axis is not None and "axis" not in found:
            found["axis"], found["axisSource"] = axis, source
            if feature:
                found["feature"] = feature
    if planar is not None:
        # An edge's own planar face says which way it opens, if the face is square to the edge's
        # circle; a planar face is its own normal.
        circle = adsk.core.Circle3D.cast(edge.geometry) or adsk.core.Arc3D.cast(edge.geometry) if edge is not None else None
        turn = _unit(circle.normal.asArray()) if circle is not None else None
        if edge is None or (turn is not None and abs(_dot(planar, turn)) > 0.99):
            found["axis"], found["axisSource"] = planar, "planarFaceNormal"
    if "axis" in found:
        found["axis"] = [round(value, 9) for value in found["axis"]]
    return found


def _point_entity(point):
    # The entity a named point was made of, as Fusion records it: the circular edge or face a
    # construction point is the centre of, the entity a sketch point projects; None for a point
    # made of no entity.
    definition = getattr(point, "definition", None)
    entity = getattr(definition, "circularEntity", None) if definition is not None else None
    return entity if entity is not None else getattr(point, "referencedEntity", None)


def _tree_points(nodes):
    # The points named os:… of the sent components, by the key of the node that holds each, as
    # {"name", "at", "source"} and, where Fusion's geometry says them, "feature", "axis" and
    # "axisSource" (`_entity_geometry`): `at` and `axis` in the node's own frame, which is its
    # component's, where Fusion keeps its points. A sketch's lone points are numbered after the
    # sketch's name when it has several.
    found = {}
    count = 0
    for node in nodes:
        component, entries = node["component"], []
        points = component.constructionPoints
        for index in range(points.count):
            construction = points.item(index)
            if construction is not None and str(construction.name).startswith(_POINT_PREFIX):
                entries.append((construction.name, construction.geometry, "constructionPoint", construction))
        sketches = component.sketches
        for index in range(sketches.count):
            sketch = sketches.item(index)
            if sketch is None or not str(sketch.name).startswith(_POINT_PREFIX):
                continue
            lone = _lone_sketch_points(sketch)
            for number, sketch_point in enumerate(lone, start=1):
                name = sketch.name if len(lone) == 1 else f"{sketch.name}-{number}"
                entries.append((name, sketch_point.worldGeometry, "sketchPoint", sketch_point))
        held = []
        for name, geometry, source, point in entries:
            if geometry is None:
                continue
            count += 1
            if count > _MAX_FIXTURE_POINTS:
                raise ValueError(f"A fixture has at most {_MAX_FIXTURE_POINTS} named points.")
            entry = {
                "name": _display_name(name, _POINT_PREFIX + "point"),
                "at": [round(value * _CM_TO_MM, 4) for value in geometry.asArray()],
                "source": source,
            }
            try:
                entity = _point_entity(point)
                if entity is not None:
                    entry.update(_entity_geometry(entity))
            except Exception:
                _log(f"Fixture: the geometry of {name} could not be read: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
            held.append(entry)
        if held:
            found[node["key"]] = held
    return found


def _joint_range(limits, scale):
    # A joint's limits (None: it has none at that end) in the unit `scale` takes Fusion's to.
    low = round(limits.minimumValue * scale, 4) if limits is not None and limits.isMinimumValueEnabled else None
    high = round(limits.maximumValue * scale, 4) if limits is not None and limits.isMaximumValueEnabled else None
    return low, high


def _tree_joint(joint, placed, by_key):
    # One of Fusion's joints among the sent nodes, generic: {"name", "kind" ("rigid", "prismatic",
    # "revolute", or "unsupported" for another motion, with Fusion's type as "motion"), "one" and
    # "two" (the paths of its two nodes from the root; none for the root), "oneGrounded" and
    # "twoGrounded" (whether Fusion has each grounded)}, and for a slide or a turn "axisOne" and
    # "axisTwo" (its unit axis in each node's own frame), "min" and "max" (None: no limit) and
    # "value": how far `one` is from `two` now along or about the axis, in millimetres or degrees.
    # A slide's value is the joint's own and how far the design has moved the nodes along it from
    # where the joint's component has them (`_moved_in_context`), as a manufacture model does.
    name = _display_name(joint.name, "Joint")
    # The joint's occurrences as they are in the design (None: its component's own, placed by `placed`).
    # Fusion may give them as proxies already; their native occurrences are in the joint's component.
    members = tuple(
        (getattr(member, "nativeObject", None) or member) if member is not None else None
        for member in (joint.occurrenceOne, joint.occurrenceTwo)
    )
    proxies = [_in_context(member, placed) if member is not None else placed for member in members]
    ends = [by_key.get(proxy.fullPathName if proxy is not None else "") for proxy in proxies]
    if ends[0] is None or ends[1] is None:
        _log("Fixture: the joint " + name + " is not between two of the sent parts.")
        return None
    entry = {
        "name": name,
        "one": ends[0]["path"],
        "two": ends[1]["path"],
        "oneGrounded": members[0] is None or bool(getattr(proxies[0], "isGrounded", False)),
        "twoGrounded": members[1] is None or bool(getattr(proxies[1], "isGrounded", False)),
    }
    motion = joint.jointMotion
    slider = adsk.fusion.SliderJointMotion.cast(motion)
    revolute = adsk.fusion.RevoluteJointMotion.cast(motion)
    if adsk.fusion.RigidJointMotion.cast(motion) is not None:
        entry["kind"] = "rigid"
        return entry
    if slider is None and revolute is None:
        entry["kind"], entry["motion"] = "unsupported", str(motion.objectType)
        return entry
    if slider is not None:
        entry["kind"] = "prismatic"
        vector, limits, scale, value = slider.slideDirectionVector, slider.slideLimits, _CM_TO_MM, slider.slideValue
    else:
        entry["kind"] = "revolute"
        vector, limits, scale, value = revolute.rotationAxisVector, revolute.rotationLimits, 180 / _HALF_TURN, revolute.rotationValue
    axis = _unit(vector.asArray())
    if axis is None:
        return None
    # The axis is in the component that has the joint: turned into each node's own frame.
    scope = by_key[placed.fullPathName if placed is not None else ""]
    in_design = _frame_turn(scope["context"], axis)
    entry["axisOne"], entry["axisTwo"] = (
        [round(item, 9) for item in _frame_turn(_frame_inverse(end["context"]), in_design)] for end in ends
    )
    entry["min"], entry["max"] = _joint_range(limits, scale)
    entry["value"] = round(value * scale, 4)
    if slider is not None:
        along = slider.slideDirectionVector
        if placed is not None:
            along.transformBy(placed.transform2)
        along = along.asArray()
        norm = sum(item * item for item in along) ** 0.5
        moved = [_moved_in_context(member, placed, proxy) for member, proxy in zip(members, proxies)]
        beyond = sum((moved[0][i] - moved[1][i]) * along[i] / norm for i in range(3)) * _CM_TO_MM
        entry["value"] = round(value * scale + beyond, 4)
        if abs(beyond) > 0.001:
            _log(f"Fixture: the slide {name} is at {entry['value']} mm in the design, {round(beyond, 4)} mm from its own value.")
    return entry


def _tree_joints(design, occurrence, nodes):
    # Fusion's joints among the sent nodes (`_tree_joint`), the suppressed ones left out.
    by_key = {node["key"]: node for node in nodes}
    found = []
    for joint, placed in _joints(design, occurrence):
        if len(found) >= _MAX_TREE_JOINTS:
            break
        try:
            if getattr(joint, "isSuppressed", False):
                continue
            entry = _tree_joint(joint, placed, by_key)
            if entry is not None:
                found.append(entry)
        except Exception:
            _log("Fixture: a joint could not be read: " + traceback.format_exc(), adsk.core.LogLevels.WarningLogLevel)
    return found


def _all_shown(nodes):
    # Whether every node of the tree and every body of each is shown and solid: then Fusion's STEP
    # of the sent component holds exactly the bodies the tree meshes.
    for node in nodes:
        if not _node_visible(node):
            return False
        placed = node["placed"]
        bodies = placed.bRepBodies if placed is not None else node["component"].bRepBodies
        if any(not body.isSolid or not body.isVisible for body in bodies):
            return False
        if node["component"].meshBodies.count:
            return False
    return True


def _tree_step(design, nodes, name, room):
    # The sent component (the tree's root's) as Fusion exports it to STEP, base64, which OpenSpindle
    # reads for the nodes' exact faces, edges and vertices; None where something of it is hidden
    # (its STEP would hold bodies the tree does not mesh), where it does not export, or where it
    # is more than `room` bytes.
    if not _all_shown(nodes):
        _log(f"Fixture: {name} has hidden parts or bodies, so it goes without its STEP.")
        return None
    folder = tempfile.mkdtemp(prefix="openspindle-step-")
    path = os.path.join(folder, "fixture.step")
    try:
        exporter = design.exportManager
        options = exporter.createSTEPExportOptions(path, nodes[0]["component"])
        if options is None or not exporter.execute(options) or not os.path.exists(path):
            _log(f"Fixture: {name} did not export to STEP.", adsk.core.LogLevels.WarningLogLevel)
            return None
        with open(path, "rb") as file:
            data = file.read()
    except Exception:
        _log(f"Fixture: could not export {name} to STEP: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
        return None
    finally:
        shutil.rmtree(folder, ignore_errors=True)
    if len(data) > room:
        _log(f"Fixture: {name}'s STEP is {len(data)} bytes, too large to send with its meshes.")
        return None
    _log(f"Fixture: {name} as STEP, {len(data)} bytes")
    return base64.b64encode(data).decode("ascii")


def _tree_snapshot(document, occurrence, name, send_id, ensure_live):
    # A sent design as a tree of nodes (POST /v3/sends/<id>/tree): {"id", "name", "documentName",
    # "version": 2, "root", "joints", "step"}. The root is the sent occurrence's own component, as it is
    # authored (its place in the design undone), or the design's. A node is {"id" (none for the
    # root), "name" (its component's), "frame" (in its parent's now), "visible", "bodies", "decals",
    # "points", "children"}: its bodies as Send fixture's parts have them, meshed in its own
    # frame, its points as `_tree_points` says them. "step" is the root's component as STEP
    # (`_tree_step`), or null.
    design = _design_of(document)
    if design is None:
        raise BridgeError(410, "The sent fixture's document has no design.")
    nodes = _tree_nodes(design, occurrence)
    frames = {node["key"]: _fixture_frame(node["placed"]) for node in nodes}
    points = _tree_points(nodes)
    size = 0
    parts = []
    entries = []
    for node in nodes:
        point, direction = frames[node["key"]]
        bodies = _node_bodies(node)
        meshed = []
        for body in bodies:
            ensure_live()
            body_name = _display_name(body.name, "Body")
            try:
                coordinates, normals, indices, color, runs = _body_mesh(body_name, body)
            except Exception:
                _log(f"Fixture: could not mesh {body_name}: {traceback.format_exc()}", adsk.core.LogLevels.WarningLogLevel)
                continue
            count = len(coordinates) // 3
            if count == 0 or len(normals) != len(coordinates) or not indices:
                continue
            size += (len(coordinates) + len(normals) + len(indices)) * 4
            if size > MAX_MODEL_BYTES:
                raise ValueError("The fixture is too detailed to send to OpenSpindle.")
            positions, turned = [], []
            for i in range(count):
                positions.extend(point(*coordinates[3 * i:3 * i + 3]))
                turned.extend(direction(*normals[3 * i:3 * i + 3]))
            entry = {
                "name": body_name,
                "positions": _encoded("f", positions),
                "normals": _encoded("f", turned),
                "indices": _encoded("I", indices),
            }
            if color:
                entry["color"] = color
            if runs:
                entry["runs"] = runs
            meshed.append(entry)
        parts.append((node["key"], node["component"].name, bodies, node["placed"]))
        record = {
            "name": _display_name(node["component"].name, "Part"),
            "frame": _node_frame(nodes, node),
            "visible": _node_visible(node),
            "bodies": meshed,
            "points": points.get(node["key"], []),
            "children": [],
        }
        if node["parent"] is not None:
            record = dict({"id": node["path"][-1]}, **record)
        entries.append(record)
    if not any(entry["bodies"] for entry in entries):
        raise ValueError("The fixture's bodies could not be meshed.")
    for decal in _fixture_decals(design, occurrence, parts, lambda placed: placed.fullPathName if placed is not None else "", frames):
        owner = decal.pop("part")
        held = entries[next(index for index, node in enumerate(nodes) if node["key"] == owner)]
        size += len(decal["image"]) * 3 // 4
        if size > MAX_MODEL_BYTES:
            raise ValueError("The fixture is too detailed to send to OpenSpindle.")
        held.setdefault("decals", []).append(decal)
    for node, entry in zip(nodes, entries):
        if node["parent"] is not None:
            entries[node["parent"]]["children"].append(entry)
    joints = _tree_joints(design, occurrence, nodes)
    _log(f"Fixture: {name} as a tree, {len(nodes)} nodes, {size} bytes, {len(joints)} joints, {sum(len(held) for held in points.values())} points")
    for node, entry in zip(nodes, entries):
        _log(
            f"Fixture: node {'/'.join(node['path']) or '(root)'} ({entry['name']}), {len(entry['bodies'])} bodies, "
            f"its frame in its parent's {entry['frame']}, {'shown' if entry['visible'] else 'hidden'}"
        )
    for joint in joints:
        _log("Fixture: joint " + json.dumps(joint))
    for key, held in points.items():
        for item in held:
            _log(f"Fixture: point {item['name']} on {key or '(root)'}: {json.dumps(item)}")
    ensure_live()
    step = _tree_step(design, nodes, name, MAX_MODEL_BYTES - size)
    return {
        "id": send_id,
        "name": name,
        "documentName": _display_name(document.name, "Untitled"),
        "version": 2,
        "root": entries[0],
        "joints": joints,
        "step": step,
    }


def _selected_occurrence(entities):
    # The one occurrence among what is selected: an occurrence, or the one a body is in.
    found = []
    for entity in entities:
        occurrence = adsk.fusion.Occurrence.cast(entity)
        if occurrence is None:
            body = adsk.fusion.BRepBody.cast(entity)
            occurrence = body.assemblyContext if body is not None else None
        if occurrence is not None and occurrence.isValid and all(occurrence != other for other in found):
            found.append(occurrence)
    return found[0] if len(found) == 1 else None


def _send_fixture(occurrence, name):
    # Hands the design (or the occurrence) to OpenSpindle as a fixture: a send it asks for,
    # announced to a running app; when none asks soon, the user is told to open it.
    document = _application().activeDocument
    design = _design_of(document) if document is not None else None
    if design is None:
        _show_error("Open a design to send as a fixture.")
        return
    if _bridge is None:
        _show_error("OpenSpindle Bridge is not running.")
        return
    try:
        nodes = _tree_nodes(design, occurrence)
    except ValueError as error:
        _show_error(str(error))
        return
    if not any(_node_bodies(node) for node in nodes):
        _show_error("The fixture has no visible solid bodies to send.")
        return
    info = {
        "kind": "fixture",
        "fixtureName": name,
        "documentName": _display_name(document.name, "Untitled"),
        "documentId": _data_file_id(document),
    }
    send_id = _bridge.begin_send(info)
    _fixture_sends[send_id] = (document, occurrence, name)
    while len(_fixture_sends) > 4:
        _fixture_sends.pop(next(iter(_fixture_sends)))
    _log("Fixture: sending " + name + " of " + info["documentName"])
    threading.Thread(target=_bridge.watch_send, args=(send_id,), name="OpenSpindleSend", daemon=True).start()


# Fusion designs, the data files whose documents can hold CAM setups and NC programs.
_DESIGN_EXTENSIONS = frozenset(("f3d",))
# How deep the active project's folders are walked.
_MAX_FOLDER_DEPTH = 32


def _is_design(data_file):
    try:
        return str(data_file.fileExtension).lower() in _DESIGN_EXTENSIONS
    except Exception:
        return False


def _open_documents(ensure_live):
    # The open documents by their data file's id, the first open of each.
    found = {}
    documents = _application().documents
    for index in range(documents.count):
        ensure_live()
        document = documents.item(index)
        if document is None or not document.isValid:
            continue
        document_id = _data_file_id(document)
        if document_id is not None and document_id not in found:
            found[document_id] = document
    return found


def _document_entry(document_id, data_file, project_name, document):
    # A design as OpenSpindle lists it: its CAM setups counted only while it is open.
    try:
        modified = int(data_file.dateModified)
        updated_at = modified * 1000 if modified > 0 else None
    except Exception:
        updated_at = None
    setup_count = None
    if document is not None:
        cam = _cam_of(document)
        setup_count = cam.setups.count if cam is not None else 0
    return {
        "id": document_id,
        "name": _display_name(data_file.name, "Untitled"),
        "projectName": project_name,
        "open": document is not None,
        "setupCount": setup_count,
        "updatedAt": updated_at,
    }


def _list_documents(ensure_live):
    # The designs in the active project's folders, open or not. Read only: walking the folders
    # opens or activates no document.
    project = _application().data.activeProject
    if project is None:
        return []
    project_name = _display_name(project.name, "Project")
    opened = _open_documents(ensure_live)
    found = []
    folders = [(project.rootFolder, 0)]
    while folders:
        folder, depth = folders.pop()
        ensure_live()
        if folder is None:
            continue
        files = folder.dataFiles
        for index in range(files.count):
            ensure_live()
            data_file = files.item(index)
            if data_file is None or not _is_design(data_file):
                continue
            document_id = str(data_file.id)
            if not 0 < len(document_id) <= MAX_DOCUMENT_ID:
                continue
            if len(found) >= MAX_DOCUMENTS:
                _log(f"Documents: {project_name} has more than {MAX_DOCUMENTS} designs; the rest are left out.")
                return found
            found.append(_document_entry(document_id, data_file, project_name, opened.get(document_id)))
        if depth < _MAX_FOLDER_DEPTH:
            children = folder.dataFolders
            for index in reversed(range(children.count)):
                folders.append((children.item(index), depth + 1))
    return found


def _opened_document(document_id, ensure_live):
    # The design `document_id`, opened in Fusion first when it is not open, and made active: what
    # OpenSpindle asks to send setups of.
    app = _application()
    document = _open_documents(ensure_live).get(document_id)
    if document is None:
        try:
            data_file = app.data.findFileById(document_id)
        except Exception:
            data_file = None
        if data_file is None:
            raise BridgeError(410, "This Fusion design was moved or deleted.")
        if not _is_design(data_file):
            raise BridgeError(400, "Only Fusion designs have setups to send.")
        ensure_live()
        document = app.documents.open(data_file, True)
        if document is None or not document.isValid:
            raise ValueError("Fusion could not open this design.")
        _log("Documents: opened " + _display_name(data_file.name, "a design"))
    if app.activeDocument != document and not document.activate():
        raise ValueError("Fusion could not show this design.")
    return document


def _send_setup_again(document_id, setup_id, ensure_live):
    # OpenSpindle's Update from Fusion: the setup `setup_id` of the design, opened and made active
    # if need be, sent again as Send to OpenSpindle sends it; the send then reaches the app as any.
    document = _opened_document(document_id, ensure_live)
    cam = _cam_of(document)
    setups = [cam.setups.item(index) for index in range(cam.setups.count)] if cam is not None else []
    setup = next(
        (item for item in setups if item is not None and _program_reference(document, item)["operationId"] == setup_id),
        None,
    )
    if setup is None:
        raise BridgeError(410, "The Fusion design no longer has this setup.")
    _log("Send: " + _display_name(setup.name, "Setup") + " again, as OpenSpindle asked")
    _send_setups(document, [setup])
    return {}


def _send_document(document_id, ensure_live):
    # A design's tile on OpenSpindle's Home: the design, opened and made active if need be, sends
    # every setup with toolpaths, as Send to OpenSpindle does with none selected; the send then
    # reaches the app as any.
    document = _opened_document(document_id, ensure_live)
    _log("Send: the setups of " + _display_name(document.name, "Untitled") + ", as OpenSpindle asked")
    _send_setups(document, _document_setups(document))
    return {}


# The designs' thumbnails being fetched from Fusion's cloud, by data file id, until each arrives or
# fails; the oldest are dropped past the most kept.
_thumbnails = {}
_MAX_THUMBNAILS = 32


def _render_design(document, size):
    # The open design `document` as it looks from the isometric top right corner, fitted, drawn by
    # Fusion at `size` pixels on a transparent background: a PNG, base64. None when Fusion cannot
    # now (a command is running, or the design cannot be shown). The user's camera and active
    # document come back as they were.
    app = _application()
    if app.userInterface.activeCommand != "SelectCommand":
        return None
    previous = app.activeDocument
    if previous != document and not document.activate():
        return None
    handle, path = tempfile.mkstemp(prefix="openspindle-", suffix=".png")
    os.close(handle)
    viewport = None
    users = None
    try:
        viewport = app.activeViewport
        # Each read is a copy of the viewport's camera: the first goes back as it was, the second
        # is turned to the isometric view.
        users = viewport.camera
        iso = viewport.camera
        iso.viewOrientation = adsk.core.ViewOrientations.IsoTopRightViewOrientation
        iso.isFitView = True
        iso.isSmoothTransition = False
        viewport.camera = iso
        viewport.refresh()
        options = adsk.core.SaveImageFileOptions.create(path)
        options.width = size[0]
        options.height = size[1]
        options.isBackgroundTransparent = True
        if not viewport.saveAsImageFileWithOptions(options):
            return None
        with open(path, "rb") as file:
            data = file.read()
        return base64.b64encode(data).decode("ascii") if data else None
    finally:
        if viewport is not None and users is not None:
            users.isSmoothTransition = False
            viewport.camera = users
            viewport.refresh()
        try:
            os.remove(path)
        except OSError:
            pass
        if previous != document and previous is not None and previous.isValid:
            previous.activate()


def _document_thumbnail(document_id, ensure_live, size=None):
    # A design's picture as a PNG: {"png": base64} once it is here, {"pending": True} while it
    # comes, {} when there is none. A design open in Fusion is drawn there at `size` pixels
    # (`_render_design`); another's is its thumbnail, a 256 x 256 PNG (DataFile.thumbnail, Fusion
    # November 2025 and later), read only: asking opens or activates no other document.
    if size is not None:
        document = _open_documents(ensure_live).get(document_id)
        if document is not None and document.isValid:
            try:
                png = _render_design(document, size)
            except Exception as error:
                _log("Documents: could not draw a design: " + str(error))
                png = None
            if png:
                return {"png": png}
    future = _thumbnails.get(document_id)
    if future is None:
        document = _open_documents(ensure_live).get(document_id)
        try:
            data_file = document.dataFile if document is not None else _application().data.findFileById(document_id)
        except Exception:
            data_file = None
        if data_file is None or not _is_design(data_file):
            return {}
        try:
            future = data_file.thumbnail
        except Exception:
            # A Fusion without thumbnails.
            return {}
        if future is None:
            return {}
        while len(_thumbnails) >= _MAX_THUMBNAILS:
            _thumbnails.pop(next(iter(_thumbnails)))
        _thumbnails[document_id] = future
    try:
        data = future.dataObject
        if data is not None:
            _thumbnails.pop(document_id, None)
            png = data.getAsBase64String()
            return {"png": png} if png else {}
        if future.state == adsk.core.FutureStates.FailedFutureState:
            _thumbnails.pop(document_id, None)
            return {}
    except Exception:
        _thumbnails.pop(document_id, None)
        return {}
    return {"pending": True}


def _handle_request(action, program_id, ensure_live, payload=None):
    if action == "documents":
        return {"documents": _list_documents(ensure_live)}
    if action == "thumbnail":
        return _document_thumbnail(program_id, ensure_live, payload)
    app = _application()
    ui = app.userInterface
    # The connection-code command has no model edits and may still be open
    # after pairing. Never cancel a user's unrelated Fusion command.
    if ui.activeCommand == _CONNECTION_ID:
        ui.commandDefinitions.itemById("SelectCommand").execute()
    if ui.activeCommand != "SelectCommand":
        raise BridgeError(409, "Finish or cancel the active command in Fusion, then try again.")
    if action == "send-setup":
        return _send_setup_again(program_id, payload, ensure_live)
    if action == "send-document":
        return _send_document(program_id, ensure_live)
    fixture = None
    # The run by tool of a sent setup to post (None: all of it), of how many.
    run, runs = None, 1
    if action == "send-tree":
        fixture = _fixture_sends.get(program_id)
        if (
            fixture is None or not fixture[0].isValid
            or (fixture[1] is not None and not fixture[1].isValid)
        ):
            raise BridgeError(410, "The sent fixture's design was closed. Send it to OpenSpindle again.")
        document = fixture[0]
        # What must stay valid while the fixture is read: its occurrence, else its document.
        program = fixture[1] if fixture[1] is not None else document
    elif action.startswith("send-"):
        sent = _sends.get(program_id)
        if sent is None or not sent[0].isValid or not all(entry[0].isValid for entry in sent[1]):
            raise BridgeError(410, "The sent setup or its document was closed. Send it to OpenSpindle again.")
        document, entries = sent
        if action == "send-link":
            return _link_project(document, payload)
        # Which of the send's programs to post or mesh the setup of: the first unless the app says.
        index = payload if isinstance(payload, int) else 0
        if not 0 <= index < len(entries):
            raise BridgeError(400, "The send has no such setup.")
        program, run, runs = entries[index]
    else:
        raise BridgeError(404, "Unknown request. Update the OpenSpindle app and Fusion add-in together.")
    previous_document = app.activeDocument
    try:
        ensure_live()
        if previous_document != document and not document.activate():
            raise BridgeError(409, "Fusion could not activate the sent setup's document.")
        ensure_live()
        if app.activeDocument != document or not document.isValid or not program.isValid:
            raise BridgeError(410, "The sent setup or its document is no longer available.")
        if ui.activeCommand != "SelectCommand":
            raise BridgeError(409, "Finish or cancel the active command in Fusion, then try again.")
        if action == "send-tree":
            _document, occurrence, name = fixture
            return _tree_snapshot(document, occurrence, name, program_id, ensure_live)
        if action == "send-part":
            # A setup's part comes with its first program only: OpenSpindle places one part on
            # the plate of a setup's programs.
            if run:
                return {"id": program_id, "bodies": []}
            return _setup_part(program, program_id, ensure_live)
        return _send_post(document, program, run, runs, program_id, ensure_live)
    finally:
        # Even a cancelled/timed-out HTTP caller cannot bypass restoration after
        # Fusion's synchronous native postProcess call returns.
        if (
            previous_document is not None and previous_document.isValid
            and previous_document != document and app.activeDocument == document
        ):
            if not previous_document.activate():
                raise BridgeError(500, "The setup was posted, but Fusion could not restore the previously active document.")


def _close_connection_dialog():
    # A pending request means Connect was clicked again: its dialog shows a new code.
    if _bridge is None or _bridge.pending_pairing() is not None:
        return
    ui = _application().userInterface
    try:
        # Only the code dialog closes, never a command the user started since.
        if ui.activeCommand == _CONNECTION_ID:
            ui.terminateActiveCommand()
    except Exception:
        pass


class _MainThreadHandler(adsk.core.CustomEventHandler):
    def __init__(self, requests):
        super().__init__()
        self.requests = requests

    def notify(self, args):
        if args.additionalInfo == PAIRED:
            _close_connection_dialog()
            return
        if args.additionalInfo.startswith(UNANSWERED):
            _send_unanswered(args.additionalInfo[len(UNANSWERED):])
            return
        self.requests.execute(args.additionalInfo, _handle_request)


class _ConnectionCreatedHandler(adsk.core.CommandCreatedEventHandler):
    def notify(self, args):
        command = args.command
        command.okButtonText = "Close"
        command.isCancelButtonVisible = False
        command.commandInputs.addTextBoxCommandInput(
            "pairingCode", "Connection code", _bridge.begin_pairing(), 1, True
        )
        command.commandInputs.addTextBoxCommandInput(
            "pairingInstructions", "",
            "Enter this code in the OpenSpindle connection dialog. "
            "Keep OpenSpindle open on this computer. The code expires in two minutes.",
            3, True,
        )


class _SendCreatedHandler(adsk.core.CommandCreatedEventHandler):
    def notify(self, args):
        handler = _SendExecuteHandler()
        if args.command.execute.add(handler):
            _handlers.append(handler)


class _SendExecuteHandler(adsk.core.CommandEventHandler):
    def notify(self, _args):
        try:
            selections = _application().userInterface.activeSelections
            entities = [selections.item(index).entity for index in range(selections.count)]
            # The selected setups (or those of the selected operations), else all of the
            # document's.
            document = _application().activeDocument
            _send_setups(document, _selected_setups(entities) or _document_setups(document))
        except BridgeError as error:
            _show_error(str(error))
        except Exception:
            _show_error("OpenSpindle could not send the setup.\n\n" + traceback.format_exc())


class _ToolProgramsCreatedHandler(adsk.core.CommandCreatedEventHandler):
    def notify(self, args):
        handler = _ToolProgramsExecuteHandler()
        if args.command.execute.add(handler):
            _handlers.append(handler)


class _ToolProgramsExecuteHandler(adsk.core.CommandEventHandler):
    def notify(self, _args):
        try:
            app = _application()
            selections = app.userInterface.activeSelections
            entities = [selections.item(index).entity for index in range(selections.count)]
            # The selected setups (or those of the selected operations), else all of the
            # document's.
            setups = _selected_setups(entities) or _document_setups(app.activeDocument)
            if not setups:
                _show_error("This document has no setup with toolpaths to make NC programs of.")
                return
            for setup in setups:
                _create_tool_programs(app.activeDocument, setup)
        except Exception:
            _show_error("OpenSpindle could not make the NC programs by tool.\n\n" + traceback.format_exc())


class _SendFixtureCreatedHandler(adsk.core.CommandCreatedEventHandler):
    # Send Fixture to OpenSpindle's dialog: the occurrence to send (none: the whole design) and
    # the fixture's name in OpenSpindle.
    def notify(self, args):
        try:
            app = _application()
            document = app.activeDocument
            design = _design_of(document) if document is not None else None
            if design is None:
                _show_error("Open a design to send as a fixture.")
                return
            selections = app.userInterface.activeSelections
            selected = _selected_occurrence([selections.item(index).entity for index in range(selections.count)])
            command = args.command
            command.okButtonText = "Send"
            inputs = command.commandInputs
            occurrence = inputs.addSelectionInput(
                "occurrence", "Occurrence",
                "The assembly to send; select none to send the whole design.",
            )
            occurrence.addSelectionFilter("Occurrences")
            occurrence.setSelectionLimits(0, 1)
            occurrence.tooltip = "The assembly to send as the fixture. Without one, the whole design is sent."
            if selected is not None:
                occurrence.addSelection(selected)
            default = _fixture_default_name(document, selected)
            name = inputs.addStringValueInput("name", "Name", default)
            name.tooltip = "The fixture's name in OpenSpindle. A fixture of that name in its library is updated."
            changed = _SendFixtureInputHandler(document, default)
            executed = _SendFixtureExecuteHandler()
            for event, handler in ((command.inputChanged, changed), (command.execute, executed)):
                if event.add(handler):
                    _handlers.append(handler)
        except Exception:
            _show_error("OpenSpindle could not start sending the fixture.\n\n" + traceback.format_exc())


class _SendFixtureInputHandler(adsk.core.InputChangedEventHandler):
    # Another occurrence chosen: the name follows it, unless the user typed one.
    def __init__(self, document, default):
        super().__init__()
        self.document = document
        self.default = default

    def notify(self, args):
        try:
            if args.input.id != "occurrence":
                return
            inputs = args.inputs
            selection = adsk.core.SelectionCommandInput.cast(inputs.itemById("occurrence"))
            name = adsk.core.StringValueCommandInput.cast(inputs.itemById("name"))
            occurrence = adsk.fusion.Occurrence.cast(selection.selection(0).entity) if selection.selectionCount else None
            default = _fixture_default_name(self.document, occurrence)
            if name.value in ("", self.default):
                name.value = default
            self.default = default
        except Exception:
            _log("Fixture: the name did not follow the occurrence: " + traceback.format_exc())


class _SendFixtureExecuteHandler(adsk.core.CommandEventHandler):
    def notify(self, args):
        try:
            inputs = args.command.commandInputs
            selection = adsk.core.SelectionCommandInput.cast(inputs.itemById("occurrence"))
            occurrence = adsk.fusion.Occurrence.cast(selection.selection(0).entity) if selection.selectionCount else None
            document = _application().activeDocument
            typed = adsk.core.StringValueCommandInput.cast(inputs.itemById("name")).value
            name = _display_name(typed, _fixture_default_name(document, occurrence))
            _send_fixture(occurrence, name)
        except Exception:
            _show_error("OpenSpindle could not send the fixture.\n\n" + traceback.format_exc())


class _MarkingMenuHandler(adsk.core.MarkingMenuEventHandler):
    # Right-clicking a setup (or an operation of one) offers Send to OpenSpindle and Create NC
    # programs by tool. Fusion keeps a marking menu's controls from one right-click to the next,
    # so the entries and their separator are taken out first and added back only for a setup.
    def notify(self, args):
        try:
            controls = args.linearMarkingMenu.controls
            for control_id in (_SEND_ID, _TOOL_PROGRAMS_ID, _SEND_SEPARATOR_ID):
                try:
                    control = controls.itemById(control_id)
                    if control is not None:
                        control.deleteMe()
                except Exception:
                    _log("Send: the context menu entry could not be taken out: " + traceback.format_exc())
            try:
                selected = _selected_setups(list(args.selectedEntities))
            except Exception:
                _log("Send: the selection could not be read: " + traceback.format_exc())
                selected = []
            if not selected:
                return
            definitions = _application().userInterface.commandDefinitions
            added = [definitions.itemById(command_id) for command_id in (_SEND_ID, _TOOL_PROGRAMS_ID)]
            added = [definition for definition in added if definition is not None]
            if added:
                controls.addSeparator(_SEND_SEPARATOR_ID)
            for definition in added:
                controls.addCommand(definition)
        except Exception:
            _log("Send: the context menu entry could not be added: " + traceback.format_exc())


def _remove_ui(ui):
    errors = []
    # Panel IDs are global. Deleting a tab alone can leave its panel behind,
    # so also find panels orphaned by an interrupted or older add-in session.
    for collection_name, item_id, label in (
        ("allToolbarPanels", _PANEL_ID, "toolbar panel"),
        ("commandDefinitions", _CONNECTION_ID, "connection command"),
        ("commandDefinitions", _SEND_ID, "send command"),
        ("commandDefinitions", _SEND_FIXTURE_ID, "send fixture command"),
        ("commandDefinitions", _TOOL_PROGRAMS_ID, "NC programs by tool command"),
    ):
        try:
            item = getattr(ui, collection_name).itemById(item_id)
            if item is not None and not item.deleteMe():
                raise ValueError("Fusion refused to delete the " + label + ".")
        except Exception as error:
            errors.append(label + ": " + str(error))
    return errors


def _cleanup():
    global _bridge, _custom_event, _custom_handler, _marking_handler
    errors = []
    if _marking_handler is not None:
        try:
            _application().userInterface.markingMenuDisplaying.remove(_marking_handler)
        except Exception as error:
            errors.append("context menu: " + str(error))
        finally:
            _marking_handler = None
    if _bridge is not None:
        # Wake workers before unregistering their main-thread event.
        try:
            _bridge.stop()
        except Exception as error:
            errors.append("local connection: " + str(error))
        finally:
            _bridge = None
    app = _application()
    if _custom_event is not None:
        try:
            if _custom_handler is not None:
                _custom_event.remove(_custom_handler)
        except Exception as error:
            errors.append("request handler: " + str(error))
        try:
            if not app.unregisterCustomEvent(_EVENT_ID):
                raise ValueError("Fusion refused to unregister the request event.")
        except Exception as error:
            errors.append("request event: " + str(error))
        finally:
            _custom_event = None
            _custom_handler = None
    # A transport or event error must not skip UI cleanup.
    errors.extend(_remove_ui(app.userInterface))
    _handlers.clear()
    _sends.clear()
    _fixture_sends.clear()
    return errors


def run(_context):
    global _bridge, _custom_event, _custom_handler, _marking_handler
    if _bridge is not None:
        return
    try:
        app = _application()
        _custom_event = app.registerCustomEvent(_EVENT_ID)
        if _custom_event is None:
            raise ValueError("Fusion could not register the OpenSpindle request event.")
        # Capture the one documented thread-safe API method on the main thread.
        fire_event = app.fireCustomEvent
        _bridge = SnapshotBridge(
            lambda request_id: fire_event(_EVENT_ID, request_id), _pairings_path()
        )
        _custom_handler = _MainThreadHandler(_bridge.requests)
        if not _custom_event.add(_custom_handler):
            raise ValueError("Fusion could not attach the OpenSpindle request handler.")
        ui = app.userInterface
        cleanup_errors = _remove_ui(ui)
        if cleanup_errors:
            raise ValueError("Could not remove the previous OpenSpindle toolbar.\n" + "\n".join(cleanup_errors))
        # One OpenSpindle panel on Manufacture's Milling tab, after Manage: Send and Send Fixture
        # on it, Connect and Create NC Programs by Tool in its menu.
        workspace = ui.workspaces.itemById("CAMEnvironment")
        milling = workspace.toolbarTabs.itemById(_MILLING_TAB_ID)
        if milling is None:
            raise ValueError("Fusion's Manufacture workspace has no Milling tab.")
        panel = milling.toolbarPanels.add(_PANEL_ID, "OpenSpindle", _MANAGE_PANEL_ID, False)
        handler = _ConnectionCreatedHandler()
        # Fusion shows a command as a toolbar button only with its icons; without them it stays
        # in the panel's menu.
        definition = ui.commandDefinitions.addButtonDefinition(
            _CONNECTION_ID, "Connect to OpenSpindle",
            "Request a connection and show its one-time code.",
            _icons("connect"),
        )
        if not definition.commandCreated.add(handler):
            raise ValueError("Fusion could not attach the OpenSpindle connection command.")
        _handlers.append(handler)
        send_handler = _SendCreatedHandler()
        send = ui.commandDefinitions.addButtonDefinition(
            _SEND_ID, "Send to OpenSpindle",
            "Open the selected setups in OpenSpindle, or update their OpenSpindle project, with "
            "their toolpaths, stock, work origin and part, each setup a plate. With none selected, "
            "every setup of the document with toolpaths goes.",
            _icons("send"),
        )
        if not send.commandCreated.add(send_handler):
            raise ValueError("Fusion could not attach the Send to OpenSpindle command.")
        _handlers.append(send_handler)
        send_control = panel.controls.addCommand(send)
        send_control.isPromotedByDefault = True
        send_control.isPromoted = True
        fixture_handler = _SendFixtureCreatedHandler()
        fixture = ui.commandDefinitions.addButtonDefinition(
            _SEND_FIXTURE_ID, "Send Fixture to OpenSpindle", _FIXTURE_TOOLTIP, _icons("send-fixture"),
        )
        if not fixture.commandCreated.add(fixture_handler):
            raise ValueError("Fusion could not attach the Send Fixture to OpenSpindle command.")
        _handlers.append(fixture_handler)
        fixture_control = panel.controls.addCommand(fixture)
        fixture_control.isPromotedByDefault = True
        fixture_control.isPromoted = True
        panel.controls.addSeparator()
        panel.controls.addCommand(definition)
        # Without icons: in the panel's menu and the setup's right-click menu only.
        tool_programs_handler = _ToolProgramsCreatedHandler()
        tool_programs = ui.commandDefinitions.addButtonDefinition(
            _TOOL_PROGRAMS_ID, "Create NC Programs by Tool",
            "Make an NC program of the selected setups for each run of operations with one tool, "
            "with the Z1 post and the settings of this document's Z1 NC program: Fusion for "
            "Personal Use posts each, as none changes tools. Making them again replaces them. "
            "With none selected, every setup of the document with toolpaths.",
        )
        if not tool_programs.commandCreated.add(tool_programs_handler):
            raise ValueError("Fusion could not attach the Create NC Programs by Tool command.")
        _handlers.append(tool_programs_handler)
        panel.controls.addCommand(tool_programs)
        _marking_handler = _MarkingMenuHandler()
        if not ui.markingMenuDisplaying.add(_marking_handler):
            raise ValueError("Fusion could not attach the OpenSpindle context menu entry.")
        # OpenSpindle's cascading post, in Fusion's local post library for NC programs to choose.
        _install_post()
        # Only accept requests once the event handler and UI are ready.
        _bridge.start()
    except Exception as error:
        cleanup_errors = _cleanup()
        message = "OpenSpindle Bridge could not start.\n\n" + str(error)
        if cleanup_errors:
            message += "\n\nCleanup also reported:\n" + "\n".join(cleanup_errors)
        _show_error(message)


def stop(_context):
    errors = _cleanup()
    if errors:
        _show_error("OpenSpindle Bridge cleanup could not finish.\n\n" + "\n".join(errors))
