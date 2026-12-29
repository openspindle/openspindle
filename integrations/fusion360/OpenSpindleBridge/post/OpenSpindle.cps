/**
  OpenSpindle's post for Autodesk Fusion.

  Run it as the cascading post of an NC program whose main post writes the NC, such as Makera's
  Z1 post. It writes no NC: Fusion gives a cascading post the main post's output, so the NC file
  stays exactly as the main post wrote it. What OpenSpindle reads of the setup goes to a file of
  its own instead, its sidecar, in a fixed folder:

    <Fusion 360 CAM>/OpenSpindle/<document>/<program>.openspindle

  <Fusion 360 CAM> is the folder Fusion's local post library (Posts) is in; <document> is the
  document's lineage id ("datafile-id") and <program> the NC program's name, both made fit for a
  file name (fileSafe). The sidecar holds OpenSpindle's markers, one per line, as the OpenSpindle
  edition of Makera's Z1 post wrote them into the NC: a header naming the program and the
  document, then the stock markers (writeStockMarkers), the setup markers (writeSetupMarkers) and
  the tree markers (writeTreeMarkers). OpenSpindle reads them as if they ended the NC.

  What Fusion does not give a post of the setup (what its parameters say of its stock, Part
  Position and WCS, its WCS and part frames in the design, its fixtures with every occurrence below
  them and their joints) comes from OpenSpindle's add-in, which writes it before it posts the
  program into the same folder: <program>.setup.json.
*/

description = "OpenSpindle";
vendor = "OpenSpindle";
legal = "";
certificationLevel = 2;
minimumRevision = 45702;
longDescription = "Run as the cascading post of an NC program: writes the setup's stock, work origin, Part Position, part and fixtures for OpenSpindle into a file of its own in Fusion's CAM folder, OpenSpindle/<document>/<program>.openspindle. Writes no NC.";

extension = "cnc";
setCodePage("utf-8");

// Milling, as a cascading post (PostCapabilities.Cascading = 32): Fusion refuses a milling
// program for a post without the milling capability.
capabilities = CAPABILITY_MILLING | (typeof CAPABILITY_CASCADING != "undefined" ? CAPABILITY_CASCADING : 32);
tolerance = spatial(0.002, MM);
allowHelicalMoves = true;
allowedCircularPlanes = undefined; // any circular motion: the post reads none of it

properties = {};

var markerFormat = createFormat({decimals:3}); // OpenSpindle markers, in millimetres
var axisFormat = createFormat({decimals:9}); // OpenSpindle markers, a unit vector's components

var receivedMachineConfiguration;

/** The folder OpenSpindle keeps its sidecars in, in Fusion's CAM folder. */
var SIDECAR_FOLDER = "OpenSpindle";
/** The sidecar's extension, and the add-in's setup file's ending. */
var SIDECAR_EXTENSION = ".openspindle";
var SETUP_ENDING = ".setup.json";

var sidecarLines = []; // what the sidecar holds, one marker a line
var sidecarFolder; // this program's folder, worked out in onOpen; "" when there is none
var sidecarName; // the program's name, fit for a file name

/** Adds a line to the sidecar. */
function emit(text) {
  sidecarLines.push(text);
}

/**
  A text fit for a file name, as OpenSpindle's add-in and app make it: each run of characters
  other than ASCII letters, digits, space, ".", "_" and "-" one "_", no space or dot at either
  end, at most 100 characters, a name Windows reserves for a device taken with "_" before it;
  `fallback` when nothing remains.
*/
function fileSafe(text, fallback) {
  var safe = String(text).replace(/[^A-Za-z0-9 ._-]+/g, "_").replace(/^[ .]+|[ .]+$/g, "");
  safe = safe.substr(0, 100).replace(/[ .]+$/g, "");
  if (!safe) {
    return fallback;
  }
  if (/^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/i.test(safe)) {
    safe = "_" + safe;
  }
  return safe;
}

/**
  Fusion's CAM folder ("Fusion 360 CAM"): the folder of the local post library (Posts) this post
  was loaded from, else the "Fusion 360 CAM" folder the post's folder is in; "" when the post was
  loaded from neither, such as from a folder of its own.
*/
function camFolder() {
  var folder;
  try {
    folder = String(getConfigurationFolder() || "").replace(/[\/\\]+$/, "");
  } catch (e) {
    return "";
  }
  var posts = /^(.+)[\/\\]Posts$/i.exec(folder);
  if (posts) {
    return posts[1];
  }
  var cam = /^(.*[\/\\]Fusion 360 CAM)(?:[\/\\]|$)/i.exec(folder);
  return cam ? cam[1] : "";
}

/** Makes `path` a folder unless it is one; whether it is one now. */
function madeFolder(path) {
  try {
    if (!FileSystem.isFolder(path)) {
      FileSystem.makeFolder(path);
    }
    return FileSystem.isFolder(path);
  } catch (e) {
    return false;
  }
}

/**
  This program's sidecar folder, <Fusion 360 CAM>/OpenSpindle/<document>, made when it is not
  there; "" when Fusion's CAM folder is unknown or the folder cannot be made. A document never
  saved has no lineage id: its programs go to "unsaved".
*/
function programFolder() {
  var cam = camFolder();
  if (!cam) {
    warning(localize("OpenSpindle's post cannot tell where Fusion keeps its CAM files, so it wrote nothing. Install it in Fusion's local post library."));
    return "";
  }
  var root = FileSystem.getCombinedPath(cam, SIDECAR_FOLDER);
  var lineage = hasGlobalParameter("datafile-id") ? getGlobalParameter("datafile-id") : "";
  var folder = FileSystem.getCombinedPath(root, fileSafe(lineage || "", "unsaved"));
  if (!madeFolder(root) || !madeFolder(folder)) {
    warning(localize("OpenSpindle's post cannot make its folder, so it wrote nothing: ") + folder);
    return "";
  }
  return folder;
}

/** A length in the post's unit in millimetres. */
function millimetres(value) {
  return unit == IN ? value * 25.4 : value;
}

/** A length in the post's unit as a marker writes it: in millimetres. */
function markerMillimetres(value) {
  return markerFormat.format(millimetres(value));
}

var setupFile; // what openSpindleSetup read, once

/**
  What OpenSpindle gives the post of the setup that Fusion does not, when it posts the program to
  import it: a file in the program's sidecar folder (<program>.setup.json) holding what the
  setup's parameters say of its stock, Part Position and WCS ("placement", version 1), which
  writeSetupMarkers passes on, and the setup's tree ("tree", version 1: its WCS and part frames
  and its fixtures with every occurrence below them and their joints), which writeTreeMarkers
  passes on, in millimetres. Empty without it.
*/
function openSpindleSetup() {
  if (setupFile === undefined) {
    setupFile = {};
    if (!sidecarFolder) {
      return setupFile;
    }
    var path = FileSystem.getCombinedPath(sidecarFolder, sidecarName + SETUP_ENDING);
    if (FileSystem.isFile(path)) {
      try {
        var parsed = JSON.parse(loadText(path, "utf-8"));
        if (parsed && typeof parsed == "object" && !Array.isArray(parsed)) {
          setupFile = parsed;
        }
      } catch (e) {
        warning(localize("OpenSpindle's setup file cannot be read, so the program's stock and fixtures are placed without it."));
      }
    }
  }
  return setupFile;
}

function isPoint(values) {
  if (!Array.isArray(values) || values.length != 3) {
    return false;
  }
  for (var i = 0; i < 3; ++i) {
    if (typeof values[i] != "number" || !isFinite(values[i])) {
      return false;
    }
  }
  return true;
}

/**
  The ids that lead to an occurrence of a fixture's design (OpenSpindle's setup file's "path"), as
  a marker's path value: each id with "%", "/", "|" and control characters as "%" and two
  hexadecimal digits, joined by "/". "" for none when `mayBeEmpty` (a joint's end that is the
  fixture itself), else undefined, as it is for anything but a list of ids.
*/
function modelPath(names, mayBeEmpty) {
  if (names === undefined && mayBeEmpty) {
    return "";
  }
  if (!Array.isArray(names) || (names.length == 0 && !mayBeEmpty)) {
    return undefined;
  }
  var parts = [];
  for (var i = 0; i < names.length; ++i) {
    if (typeof names[i] != "string" || names[i].length == 0) {
      return undefined;
    }
    parts.push(names[i].replace(/[%\/|\x00-\x1f\x7f]/g, function(character) {
      var code = character.charCodeAt(0);
      return "%" + (code < 16 ? "0" : "") + code.toString(16).toUpperCase();
    }));
  }
  return parts.join("/");
}

/** An object in OpenSpindle's setup file, or an empty one for anything else. */
function setupObject(value) {
  return (value && typeof value == "object" && !Array.isArray(value)) ? value : {};
}

/** A text fit for a marker's value: no bar or control characters, trimmed, at most 100 characters; "" for anything but a text. */
function markerText(value) {
  if (typeof value != "string") {
    return "";
  }
  return value.replace(/[|\x00-\x1f\x7f]+/g, " ").replace(/^\s+|\s+$/g, "").substr(0, 100);
}

/** A number of OpenSpindle's setup file, in millimetres, as a marker writes it; undefined for anything but a number. */
function fileMillimetres(value) {
  return (typeof value == "number" && isFinite(value)) ? markerFormat.format(value) : undefined;
}

/** A box (lower and upper Vectors in the post's unit) as a marker's entries, in millimetres. */
function boxEntries(lower, upper) {
  return [
    ["x_low", markerMillimetres(lower.x)], ["y_low", markerMillimetres(lower.y)], ["z_low", markerMillimetres(lower.z)],
    ["x_high", markerMillimetres(upper.x)], ["y_high", markerMillimetres(upper.y)], ["z_high", markerMillimetres(upper.z)]
  ];
}

/** A box of OpenSpindle's setup file ([x, y, z] corners in millimetres) as a marker's entries. */
function fileBoxEntries(lower, upper) {
  return [
    ["x_low", markerFormat.format(lower[0])], ["y_low", markerFormat.format(lower[1])], ["z_low", markerFormat.format(lower[2])],
    ["x_high", markerFormat.format(upper[0])], ["y_high", markerFormat.format(upper[1])], ["z_high", markerFormat.format(upper[2])]
  ];
}

/** Fusion's global parameters `<name>-x`, `-y` and `-z` as a Vector in the post's unit; undefined without all three. */
function globalVector(name) {
  var axes = ["x", "y", "z"];
  var values = [];
  for (var i = 0; i < 3; ++i) {
    var key = name + "-" + axes[i];
    if (!hasGlobalParameter(key)) {
      return undefined;
    }
    var value = getGlobalParameter(key);
    if (typeof value != "number" || !isFinite(value)) {
      return undefined;
    }
    values.push(value);
  }
  return new Vector(values[0], values[1], values[2]);
}

/** A Vector in the post's unit as a marker's x, y and z entries, in millimetres. */
function vectorEntries(vector) {
  return [["x", markerMillimetres(vector.x)], ["y", markerMillimetres(vector.y)], ["z", markerMillimetres(vector.z)]];
}

/** A point of OpenSpindle's setup file ([x, y, z] in millimetres) as a marker's entries, with `prefix` before x, y and z; none for anything but a point. */
function pointEntries(values, prefix) {
  if (!isPoint(values)) {
    return [];
  }
  return [[prefix + "x", markerFormat.format(values[0])], [prefix + "y", markerFormat.format(values[1])], [prefix + "z", markerFormat.format(values[2])]];
}

/**
  A setup parameter as Fusion gives it to the section ("operation:<name>"), as a text; "" when it
  gives none. Only for texts (modes and box points): a missing one is left out.
*/
function sectionText(section, name) {
  var key = "operation:" + name;
  return section.hasParameter(key) ? markerText(String(section.getParameter(key))) : "";
}

/** A global parameter Fusion gives the post, or undefined. */
function globalParameter(name) {
  return hasGlobalParameter(name) ? getGlobalParameter(name) : undefined;
}

/**
  Writes one of OpenSpindle's setup markers, ";@OPENSPINDLE|<kind>|v=1|<key>=<value>|…", with the
  entries ([key, value]) that have a value; nothing when none has one.
*/
function writeSetupMarker(kind, entries) {
  var line = markerLine(kind, entries);
  if (line) {
    emit(line);
  }
}

/** One of OpenSpindle's setup markers (`writeSetupMarker`) as a line; "" when no entry has a value. */
function markerLine(kind, entries) {
  var text = "";
  for (var i = 0; i < entries.length; ++i) {
    var value = entries[i][1];
    if (value !== undefined && value !== "") {
      text += "|" + entries[i][0] + "=" + value;
    }
  }
  return text ? ";@OPENSPINDLE|" + kind + "|v=1" + text : "";
}

/**
  Writes the sidecar's header, which names what it is of, so that OpenSpindle can tell it belongs
  to an NC file:
    ;@OPENSPINDLE|SIDECAR|v=1|program=<programName>|document=<datafile-id>|document_path=…|setup=…
  the NC program's name, the document's lineage id (none for a document never saved), and the
  document's and setup's names.
*/
function writeHeader() {
  writeSetupMarker("SIDECAR", [
    ["program", markerText((typeof programName != "undefined" && programName) ? String(programName) : "")],
    ["document", markerText(globalParameter("datafile-id"))],
    ["document_path", markerText(globalParameter("document-path"))],
    ["setup", markerText(globalParameter("job-description"))]
  ]);
}

/**
  Writes what the setup says of where its stock, part and work origin are, as OpenSpindle's setup
  markers (version 1), each entry only when it is known, in millimetres along the WCS axes unless
  said otherwise. What only the setup's parameters hold comes from OpenSpindle's setup file
  ("placement", which the add-in writes when it posts the program); without it, from the section's
  parameters where Fusion gives them, else it is left out. Nothing is assumed.
    ;@OPENSPINDLE|SETUP_STOCK|v=1|kind=<stock-type>|mode=<job_stockMode>
      the stock's kind as Fusion tells the post ("box", "cylinder", "tube", "custom") and the
      setup's stock mode ("default" is the relative box, "fixedbox", "fixedcylinder", …);
    ;@OPENSPINDLE|SETUP_STOCK_OFFSETS|v=1|mode=…|sides=…|top=…|bottom=…|x_front=…|x_back=…|…
      a relative stock's offsets from the model (job_stockOffset*), from the setup file only;
    ;@OPENSPINDLE|SETUP_STOCK_CYLINDER|v=1|diameter=…|inner_diameter=…
      a cylinder or tube stock's diameters;
    ;@OPENSPINDLE|SETUP_MODEL_PLANE|v=1|rx=…|ry=…|rz=…|ux=…|uy=…|uz=…|fx=…|fy=…|fz=…
      the section's model plane (getModelPlane): its right, up and forward rows, which turn the
      design's axes into the WCS's;
    ;@OPENSPINDLE|SETUP_PART_POSITION|v=1|enabled=<0|1>|attach_mode=…|attach_box_point=…|distance_x=…|distance_y=…|distance_z=…
      Part Position: on or off (job_position), the part attach point's mode and box point
      (job_positionReference_origin_mode, _boxPoint), and its X, Y and Z distances along the
      design's axes (job_positionX/Y/ZOffset);
    ;@OPENSPINDLE|SETUP_MODEL_BOX|v=1|from=<setup|post>|x_low=…|y_low=…|z_low=…|x_high=…|y_high=…|z_high=…
      the setup's model box: its surfaceX/Y/Z Low/High parameters from the setup file ("setup"),
      else the post's part-lower-* and part-upper-* parameters ("post");
    ;@OPENSPINDLE|SETUP_PART_POINT|v=1|kind=…|x=…|y=…|z=…
      the selected part attach point (job_positionReference_origin_point): its kind and where it
      is, from the setup file only;
    ;@OPENSPINDLE|SETUP_FIXTURE_ATTACHMENT|v=1|x=…|y=…|z=…|xx=…|xy=…|xz=…|yx=…|yy=…|yz=…|zx=…|zy=…|zz=…
      the setup's fixture attachment, its fixture coordinate system (getFCSOrigin, getFCSPlane),
      when one is selected;
    ;@OPENSPINDLE|SETUP_WCS|v=1|origin_mode=…|origin_box_point=…|orientation_mode=…|work_offset=…
      the WCS origin's mode and box point (wcs_origin_mode, wcs_origin_boxPoint), its orientation
      mode (wcs_orientation_mode) and the work offset (0 and 1 are G54);
    ;@OPENSPINDLE|SETUP_WCS_POINT|v=1|kind=…|x=…|y=…|z=…
      the point picked as the WCS origin (wcs_origin_point): its kind ("vertex", "edge",
      "sketchPoint", "constructionPoint") and where it is, from the setup file only.
*/
function writeSetupMarkers() {
  var section = getSection(0);
  var placement = setupObject(openSpindleSetup().placement);
  var stock = setupObject(placement.stock);
  var offsets = setupObject(stock.offsets);
  var cylinder = setupObject(stock.cylinder);
  var part = setupObject(placement.partPosition);
  var wcs = setupObject(placement.wcs);
  var picked = setupObject(wcs.originPoint);

  var kind = markerText(globalParameter("stock-type"));
  writeSetupMarker("SETUP_STOCK", [
    ["kind", kind],
    ["mode", markerText(stock.mode) || sectionText(section, "job_stockMode")]
  ]);

  writeSetupMarker("SETUP_STOCK_OFFSETS", [
    ["mode", markerText(offsets.mode)],
    ["sides", fileMillimetres(offsets.sides)],
    ["top", fileMillimetres(offsets.top)],
    ["bottom", fileMillimetres(offsets.bottom)],
    ["x_front", fileMillimetres(offsets.xFront)],
    ["x_back", fileMillimetres(offsets.xBack)],
    ["y_front", fileMillimetres(offsets.yFront)],
    ["y_back", fileMillimetres(offsets.yBack)],
    ["z_front", fileMillimetres(offsets.zFront)],
    ["z_back", fileMillimetres(offsets.zBack)]
  ]);

  // Fusion gives the post a cylinder's or tube's diameters in millimetres.
  var round = kind == "cylinder" || kind == "tube";
  var diameter = round ? fileMillimetres(globalParameter("stock-diameter")) : undefined;
  var inner = (kind == "tube") ? fileMillimetres(globalParameter("stock-diameter-inner")) : undefined;
  writeSetupMarker("SETUP_STOCK_CYLINDER", [
    ["diameter", (diameter !== undefined) ? diameter : fileMillimetres(cylinder.diameter)],
    ["inner_diameter", (inner !== undefined) ? inner : fileMillimetres(cylinder.innerDiameter)]
  ]);

  var plane = section.getModelPlane();
  if (plane) {
    var rows = [["r", plane.right], ["u", plane.up], ["f", plane.forward]];
    var entries = [];
    for (var row = 0; row < rows.length; ++row) {
      entries.push([rows[row][0] + "x", axisFormat.format(rows[row][1].x)]);
      entries.push([rows[row][0] + "y", axisFormat.format(rows[row][1].y)]);
      entries.push([rows[row][0] + "z", axisFormat.format(rows[row][1].z)]);
    }
    writeSetupMarker("SETUP_MODEL_PLANE", entries);
  }

  writeSetupMarker("SETUP_PART_POSITION", [
    ["enabled", (typeof part.enabled == "boolean") ? (part.enabled ? "1" : "0") : undefined],
    ["attach_mode", markerText(part.attachMode) || sectionText(section, "job_positionReference_origin_mode")],
    ["attach_box_point", markerText(part.attachBoxPoint) || sectionText(section, "job_positionReference_origin_boxPoint")]
  ].concat(pointEntries(part.distances, "distance_")));

  var modelBox = setupObject(placement.modelBox);
  if (isPoint(modelBox.lower) && isPoint(modelBox.upper)) {
    writeSetupMarker("SETUP_MODEL_BOX", [["from", "setup"]].concat(fileBoxEntries(modelBox.lower, modelBox.upper)));
  } else {
    var modelLower = globalVector("part-lower");
    var modelUpper = globalVector("part-upper");
    if (modelLower && modelUpper) {
      writeSetupMarker("SETUP_MODEL_BOX", [["from", "post"]].concat(boxEntries(modelLower, modelUpper)));
    }
  }
  var partPoint = setupObject(part.point);
  var partPointEntries = pointEntries(partPoint.point, "");
  if (partPointEntries.length) {
    writeSetupMarker("SETUP_PART_POINT", [["kind", markerText(partPoint.kind)]].concat(partPointEntries));
  }
  if (typeof section.getFCSOrigin == "function" && typeof section.getFCSPlane == "function") {
    var fcsOrigin = section.getFCSOrigin();
    var fcsPlane = section.getFCSPlane();
    if (fcsOrigin && fcsPlane) {
      var fcs = vectorEntries(fcsOrigin);
      var fcsRows = [["x", fcsPlane.right], ["y", fcsPlane.up], ["z", fcsPlane.forward]];
      for (var fcsRow = 0; fcsRow < fcsRows.length; ++fcsRow) {
        fcs.push([fcsRows[fcsRow][0] + "x", axisFormat.format(fcsRows[fcsRow][1].x)]);
        fcs.push([fcsRows[fcsRow][0] + "y", axisFormat.format(fcsRows[fcsRow][1].y)]);
        fcs.push([fcsRows[fcsRow][0] + "z", axisFormat.format(fcsRows[fcsRow][1].z)]);
      }
      writeSetupMarker("SETUP_FIXTURE_ATTACHMENT", fcs);
    }
  }

  writeSetupMarker("SETUP_WCS", [
    ["origin_mode", markerText(wcs.originMode) || sectionText(section, "wcs_origin_mode")],
    ["origin_box_point", markerText(wcs.originBoxPoint) || sectionText(section, "wcs_origin_boxPoint")],
    ["orientation_mode", markerText(wcs.orientationMode) || sectionText(section, "wcs_orientation_mode")],
    ["work_offset", (typeof section.workOffset == "number" && isFinite(section.workOffset)) ? section.workOffset : undefined]
  ]);

  var point = pointEntries(picked.point, "");
  if (point.length) {
    writeSetupMarker("SETUP_WCS_POINT", [["kind", markerText(picked.kind)]].concat(point));
  }
}

/**
  Writes the stock the setup machines as OpenSpindle markers, in millimetres along the WCS axes:
    ;@OPENSPINDLE|STOCK|width=<X>|depth=<Y>|height=<Z>
      the stock box's size;
    ;@OPENSPINDLE|WORK_ORIGIN|x=<X>|y=<Y>|z=<Z>
      the WCS origin, the program's zero, from the stock's front-left bottom corner.
*/
function writeStockMarkers() {
  var workpiece = getWorkpiece();
  var size = Vector.diff(workpiece.upper, workpiece.lower);
  if (!(size.x > 0 && size.y > 0 && size.z > 0)) {
    warning(localize("The setup's stock has no size, so the program describes no stock."));
    return;
  }
  var lower = workpiece.lower;
  emit(";@OPENSPINDLE|STOCK" +
    "|width=" + markerMillimetres(size.x) +
    "|depth=" + markerMillimetres(size.y) +
    "|height=" + markerMillimetres(size.z));
  emit(";@OPENSPINDLE|WORK_ORIGIN" +
    "|x=" + markerMillimetres(-lower.x) +
    "|y=" + markerMillimetres(-lower.y) +
    "|z=" + markerMillimetres(-lower.z));
}

/**
  A frame of OpenSpindle's setup file ({"origin": [x, y, z], "axes": [X, Y, Z]}, millimetres and unit
  vectors) as a marker's entries: its origin ox, oy and oz, then its X, Y and Z axes xx, xy, xz,
  yx, yy, yz, zx, zy and zz; none for anything but a frame.
*/
function frameEntries(frame) {
  var axes = frame ? frame.axes : undefined;
  if (!frame || !isPoint(frame.origin) || !Array.isArray(axes) || axes.length != 3 ||
    !isPoint(axes[0]) || !isPoint(axes[1]) || !isPoint(axes[2])) {
    return [];
  }
  var names = ["x", "y", "z"];
  var entries = [];
  for (var i = 0; i < 3; ++i) {
    entries.push(["o" + names[i], markerFormat.format(frame.origin[i])]);
  }
  for (var along = 0; along < 3; ++along) {
    for (var component = 0; component < 3; ++component) {
      entries.push([names[along] + names[component], axisFormat.format(axes[along][component])]);
    }
  }
  return entries;
}

/** A unit vector of OpenSpindle's setup file as a marker's entries, with `prefix` before x, y and z; none for anything but a vector. */
function axisEntries(values, prefix) {
  if (!isPoint(values)) {
    return [];
  }
  return [[prefix + "x", axisFormat.format(values[0])], [prefix + "y", axisFormat.format(values[1])], [prefix + "z", axisFormat.format(values[2])]];
}

/** Entries with `prefix` before their keys. */
function prefixedEntries(entries, prefix) {
  var found = [];
  for (var i = 0; i < entries.length; ++i) {
    found.push([prefix + entries[i][0], entries[i][1]]);
  }
  return found;
}


/** A text the machine model gives (getVendor, getModel, getDescription), "" when it gives none. */
function machineText(getter) {
  try {
    return (typeof machineConfiguration[getter] == "function") ? markerText(String(machineConfiguration[getter]())) : "";
  } catch (e) {
    return "";
  }
}

/**
  Writes the setup as OpenSpindle's tree markers (version 1), after the others: the WCS in the
  design, the part and fixtures in the WCS, the stock box, the machine and Part Position. Each only
  when it is known, in millimetres, a frame as `frameEntries` writes it, a path as `modelPath` does
  (the ids from the fixture, joined by "/", none for the fixture itself); the add-in's setup file
  ("tree") holds what only the add-in reads of the design.
    ;@OPENSPINDLE|TREE_WCS|v=1|<frame>
      the setup's WCS: its frame in the design;
    ;@OPENSPINDLE|TREE_PART|v=1|name=…|<frame>
      the part, meshed in the design's own coordinates: the design's frame in the WCS;
    ;@OPENSPINDLE|TREE_STOCK|v=1|kind=<stock-type>|x_low=…|y_low=…|z_low=…|x_high=…|y_high=…|z_high=…
      the stock box (getWorkpiece) in the WCS;
    ;@OPENSPINDLE|TREE_MACHINE|v=1|name=<getDescription>|vendor=…|model=…
      the machine model Fusion gave the post, when it gave one;
    ;@OPENSPINDLE|TREE_PART_POSITION|v=1|enabled=<0|1>|table_x=…|table_y=…|table_z=…|distance_x=…|distance_y=…|distance_z=…|attach_x=…|attach_y=…|attach_z=…
      Part Position: the machine model's table attach point in its coordinates (getTableAttachPoint),
      the distances along the table's axes (job_positionX/Y/ZOffset), and the part attach point
      (getPartAttachPoint) in the WCS, which already holds the distances: what it is attached by
      is the setup's attach mode and box point (SETUP_PART_POSITION);
    ;@OPENSPINDLE|TREE_FIXTURE|v=1|id=<occurrence>|component=<component>|<frame>
      for each fixture of the setup: its occurrence's name, its component's, and its frame in the WCS;
    ;@OPENSPINDLE|TREE_NODE|v=1|fixture=<id>|path=<ids>|name=<component>|visible=<0|1>|<frame>
      each occurrence below it, parents first: its frame in its parent's as the manufacture model has
      it;
    ;@OPENSPINDLE|TREE_JOINT|v=1|fixture=<id>|name=…|kind=<rigid|prismatic|revolute|unsupported>|motion=…|one=<path>|two=<path>|one_grounded=<0|1>|two_grounded=<0|1>|axis_one_x=…|…|axis_two_x=…|…|min=…|max=…|value=…
      each of its joints between two of its nodes (a path none: the fixture itself): the axis of a
      slide or a turn in each node's own frame, its limits (none: unlimited) and how far `one` is
      from `two` now, in millimetres or degrees.
*/
function writeTreeMarkers() {
  var section = getSection(0);
  var tree = setupObject(openSpindleSetup().tree);
  var placement = setupObject(openSpindleSetup().placement);
  var part = setupObject(placement.partPosition);

  var wcsFrame = frameEntries(tree.wcs);
  if (wcsFrame.length) {
    writeSetupMarker("TREE_WCS", wcsFrame);
  }
  var treePart = setupObject(tree.part);
  var partFrame = frameEntries(treePart.frame);
  if (partFrame.length) {
    writeSetupMarker("TREE_PART", [["name", markerText(treePart.name)]].concat(partFrame));
  }

  var workpiece = getWorkpiece();
  var size = Vector.diff(workpiece.upper, workpiece.lower);
  if (size.x > 0 && size.y > 0 && size.z > 0) {
    writeSetupMarker("TREE_STOCK", [["kind", markerText(globalParameter("stock-type"))]].concat(boxEntries(workpiece.lower, workpiece.upper)));
  }

  if (receivedMachineConfiguration) {
    writeSetupMarker("TREE_MACHINE", [
      ["name", machineText("getDescription")],
      ["vendor", machineText("getVendor")],
      ["model", machineText("getModel")]
    ]);
  }

  var entries = [["enabled", (typeof part.enabled == "boolean") ? (part.enabled ? "1" : "0") : undefined]];
  var attach = section.getPartAttachPoint();
  if (attach && receivedMachineConfiguration && typeof machineConfiguration.getTableAttachPoint == "function") {
    var table = machineConfiguration.getTableAttachPoint();
    if (table && isFinite(table.x) && isFinite(table.y) && isFinite(table.z)) {
      entries = entries.concat(prefixedEntries(vectorEntries(table), "table_"));
    }
  }
  entries = entries.concat(pointEntries(part.distances, "distance_"));
  if (attach) {
    entries = entries.concat(prefixedEntries(vectorEntries(attach), "attach_"));
  }
  writeSetupMarker("TREE_PART_POSITION", entries);

  var fixtures = Array.isArray(tree.fixtures) ? tree.fixtures : [];
  for (var f = 0; f < fixtures.length; ++f) {
    writeTreeFixture(setupObject(fixtures[f]));
  }
}

/** The most marker lines and bytes of them OpenSpindle reads of a sidecar (SIDECAR_MARKER_LINES, SIDECAR_MARKER_BYTES). */
var SIDECAR_LINE_LIMIT = 512;
var SIDECAR_BYTE_LIMIT = 64 * 1024;

/** The bytes a text takes as UTF-8. */
function utf8Length(text) {
  var bytes = 0;
  for (var i = 0; i < text.length; ++i) {
    var code = text.charCodeAt(i);
    if (code >= 0xD800 && code < 0xDC00 && i + 1 < text.length) {
      bytes += 4;
      ++i;
    } else {
      bytes += code < 0x80 ? 1 : (code < 0x800 ? 2 : 3);
    }
  }
  return bytes;
}

/** Adds the lines of one fixture's tree to the sidecar if they all fit within what OpenSpindle reads of it, else none of them. */
function emitWhole(name, lines) {
  var bytes = 0;
  for (var i = 0; i < sidecarLines.length; ++i) {
    bytes += utf8Length(sidecarLines[i]) + 1;
  }
  for (var j = 0; j < lines.length; ++j) {
    bytes += utf8Length(lines[j]) + 1;
  }
  if (sidecarLines.length + lines.length > SIDECAR_LINE_LIMIT || bytes > SIDECAR_BYTE_LIMIT) {
    warning(localize("The tree of the fixture is too large for the sidecar, so OpenSpindle gets none of it: ") + name);
    return;
  }
  for (var k = 0; k < lines.length; ++k) {
    emit(lines[k]);
  }
}

/** Writes a fixture of OpenSpindle's setup file's tree (TREE_FIXTURE), its nodes (TREE_NODE) and its joints (TREE_JOINT), all or none. */
function writeTreeFixture(item) {
  var id = markerText(item.id);
  var frame = frameEntries(item.frame);
  if (!id || !frame.length) {
    return;
  }
  var lines = [markerLine("TREE_FIXTURE", [["id", id], ["component", markerText(item.component)]].concat(frame))];
  var nodes = Array.isArray(item.nodes) ? item.nodes : [];
  for (var n = 0; n < nodes.length; ++n) {
    var node = setupObject(nodes[n]);
    var path = modelPath(node.path, false);
    var nodeFrame = frameEntries(node.frame);
    if (path && nodeFrame.length) {
      lines.push(markerLine("TREE_NODE", [
        ["fixture", id], ["path", path], ["name", markerText(node.name)], ["visible", node.visible === false ? "0" : "1"]
      ].concat(nodeFrame)));
    }
  }
  var joints = Array.isArray(item.joints) ? item.joints : [];
  var kinds = {rigid:true, prismatic:true, revolute:true, unsupported:true};
  for (var j = 0; j < joints.length; ++j) {
    var joint = setupObject(joints[j]);
    var kind = markerText(joint.kind);
    var one = Array.isArray(joint.one) ? modelPath(joint.one, true) : undefined;
    var two = Array.isArray(joint.two) ? modelPath(joint.two, true) : undefined;
    if (!kinds.hasOwnProperty(kind) || one === undefined || two === undefined) {
      continue;
    }
    lines.push(markerLine("TREE_JOINT", [
      ["fixture", id], ["name", markerText(joint.name)], ["kind", kind], ["motion", markerText(joint.motion)],
      ["one", one], ["two", two],
      ["one_grounded", joint.oneGrounded === true ? "1" : "0"], ["two_grounded", joint.twoGrounded === true ? "1" : "0"]
    ].concat(
      axisEntries(joint.axisOne, "axis_one_"), axisEntries(joint.axisTwo, "axis_two_"),
      [["min", fileMillimetres(joint.min)], ["max", fileMillimetres(joint.max)], ["value", fileMillimetres(joint.value)]]
    )));
  }
  emitWhole(id, lines);
}

function onOpen() {
  // Nothing goes to the output, which is the main post's NC file.
  redirectToBuffer();
  receivedMachineConfiguration = machineConfiguration.isReceived();
  sidecarName = fileSafe((typeof programName != "undefined" && programName) ? programName : "", "program");
  sidecarFolder = programFolder();
  if (!sidecarFolder || getNumberOfSections() == 0) {
    return;
  }
  try {
    writeHeader();
    writeStockMarkers();
    writeSetupMarkers();
  } catch (e) {
    warning(localize("OpenSpindle's post could not read all of the setup: ") + e);
  }
  // After the others, which OpenSpindle reads first where the sidecar is long.
  try {
    writeTreeMarkers();
  } catch (e) {
    warning(localize("OpenSpindle's post could not read all of the setup's tree: ") + e);
  }
}

// The toolpath is the main post's: nothing of it is written here.
function onParameter() {}
function onSection() {}
function onSectionEnd() {}
function onComment() {}
function onPassThrough() {}
function onDwell() {}
function onSpindleSpeed() {}
function onRadiusCompensation() {}
function onMovement() {}
function onCommand() {}
function onRapid() {}
function onLinear() {}
function onRapid5D() {}
function onLinear5D() {}
function onCircular() {}
function onCycle() {}
function onCyclePoint() {}
function onCycleEnd() {}

function onClose() {
  // The buffer that kept anything off the NC file is dropped; the sidecar goes to its own file.
  closeRedirection();
  if (!sidecarFolder || !sidecarLines.length) {
    return;
  }
  var path = FileSystem.getCombinedPath(sidecarFolder, sidecarName + SIDECAR_EXTENSION);
  try {
    redirectToFile(path);
    for (var i = 0; i < sidecarLines.length; ++i) {
      writeln(sidecarLines[i]);
    }
    closeRedirection();
  } catch (e) {
    warning(localize("OpenSpindle's post could not write ") + path + ": " + e);
  }
}
