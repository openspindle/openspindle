//! Picking in the 3D view: the Pick buttons of the operation inspector and of a model's point,
//! and the purposes a view's selecting takes them for (what a click may select there, what
//! selecting does, the cursor and the card), and the scene's highlight input. A project's view
//! picks for its setups; a model's document's view places a point. The view selects for a
//! purpose as it does plainly (`SelectionVm`).

use openspindle_ports::ParamKey;
use std::sync::Arc;

use openspindle_app::StepKind;
use openspindle_app::{AppState, Command, DesignCmd, DesignItem, Document, PickMode, PrepareCmd, ShellCmd};
use openspindle_ports::composition::{Entity, Frame3, GeometryRef, NodeId, NodeRef};
use openspindle_ports::host::ModelInfo;
use openspindle_ports::{
    FlowSubject, ItemRef, OperationOutline, ParamValue, ProbingTask, SetupOutline, StrategyId, Visibility,
};
use openspindle_scene::PickId;

use super::action;
use crate::icon::IconId;
use crate::scene_build::{PATH_DISPLAY_LIFT, PickingInput, SceneMemo, Visibilities};
use crate::vm::Availability;
use crate::vm::{
    ActionVm, PickCursor, PickEdgeVm, PickPathsVm, PickPointVm, PickTable, SelectCardVm, SelectKinds,
    SelectOn, SelectionVm,
};

/// The Pick button (`PickButton`): "Picking in the 3D view…" and pressed while `mode` picks,
/// when a press ends it; else `label`, disabled with `reason` when it cannot pick.
pub(super) fn button(state: &AppState, mode: PickMode, label: &str, reason: Option<&str>) -> ActionVm {
    labelled(state, mode, label, "Picking in the 3D view…", reason)
}

/// [`button`] that says `picking` while `mode` picks.
pub(super) fn labelled(
    state: &AppState,
    mode: PickMode,
    label: &str,
    picking: &str,
    reason: Option<&str>,
) -> ActionVm {
    let is_picking = state.prepare.picking.as_ref() == Some(&mode);
    let (label, command) = match is_picking {
        true => (picking, Command::Prepare(PrepareCmd::Pick(None))),
        false => (label, Command::Prepare(PrepareCmd::Pick(Some(mode)))),
    };
    let mut action = action(state, label, command).with_icon(IconId::Crosshair).with_pressed(is_picking);
    if let Some(reason) = reason.filter(|_| !is_picking) {
        action.availability = Availability::unavailable(reason);
    }
    action
}

/// The picking that shows: with the project in front to prepare, for an operation still on its
/// setup whose inspector shows, or for an occurrence of the setup whose inspector shows (the app ends
/// picking once it no longer does).
fn active(state: &AppState) -> Option<(&PickMode, &SetupOutline, Option<&OperationOutline>)> {
    if !state.shell.preparing() {
        return None;
    }
    let mode = state.prepare.picking.as_ref()?;
    if state.workspace.outline.selected.as_ref() != Some(mode.setup()) {
        return None;
    }
    let shown = state.prepare.selection.iter().find_map(|item| match item {
        ItemRef::Operation { setup: plate, operation }
        | ItemRef::Section { setup: plate, operation, .. }
        | ItemRef::Path { setup: plate, operation, .. }
            if plate == mode.setup() =>
        {
            Some(operation)
        }
        _ => None,
    });
    if shown != mode.operation() {
        return None;
    }
    let plate = state.workspace.outline.setup(mode.setup())?;
    let operation = match mode.operation() {
        Some(id) => Some(plate.operations.iter().find(|operation| operation.id == *id)?),
        None => None,
    };
    Some((mode, plate, operation))
}

/// What the scene highlights while picking; on an interactive flow's Choose step, what its
/// operation probes too, as picking it would.
pub(super) fn scene_input(state: &AppState) -> Option<PickingInput> {
    if let Some((mode, ..)) = active(state) {
        return Some(PickingInput { mode: mode.clone(), hover: state.prepare.pick_hover });
    }
    let flow = state.prepare.flow.as_ref().filter(|flow| flow.step_kind() == Some(StepKind::Choose))?;
    if !state.shell.preparing() {
        return None;
    }
    // A strategy's run has no operation, so nothing it probes to show.
    let FlowSubject::Operation { setup: plate, operation } = &flow.subject else { return None };
    Some(PickingInput {
        mode: PickMode::Datum { setup: plate.clone(), operation: operation.clone() },
        hover: None,
    })
}

/// The project's view's selecting for a picking's purpose, while it lasts: a point of what is
/// under the pointer (and the targets a probing offers), what it offers, or a path.
pub(super) fn vm(state: &AppState, memo: &SceneMemo) -> Option<SelectionVm> {
    let (mode, plate, operation) = active(state)?;
    let index = state.workspace.outline.setups.iter().position(|item| item.id == plate.id)?;
    let plate_root = memo.layout().get(index)?.root;
    // The solids of the setup a point is taken on.
    let anchors = || {
        let picks = memo.picks();
        let on_plate = picks.iter().filter(|(_, pick)| pick.use_on(&plate.id).is_some());
        Some(on_plate.map(|(id, _)| id).collect::<Vec<PickId>>())
    };
    let points = SelectKinds { points: true, ..SelectKinds::default() };
    let base = |kinds: SelectKinds, cursor: PickCursor, title: &str, hint: String| SelectionVm {
        kinds,
        cursor,
        card: Some(SelectCardVm { title: title.to_owned(), hint }),
        end: Some(Command::Prepare(PrepareCmd::Pick(None))),
        on: SelectOn::Setup { root: plate_root },
        ..SelectionVm::select(SelectKinds::default())
    };
    let offered = SelectKinds::default();
    if let PickMode::UsePoint { id, .. } = mode {
        let root = plate.assembly.root.as_ref()?;
        let member = root.find(&NodeRef::root(id))?;
        let hint = "Click the point of another model it goes on. Esc to cancel.".to_owned();
        let points = use_points(plate, id, &plate_root);
        return Some(SelectionVm { points, ..base(offered, PickCursor::PointingHand, &member.name, hint) });
    }
    if let PickMode::ModelPoint { point, .. } = mode {
        return model_point(state, plate, point, &plate_root).map(|on| SelectionVm {
            anchors: anchors(),
            on,
            ..base(points, PickCursor::Crosshair, &on_title(plate, point), POINT_HINT.to_owned())
        });
    }
    // A strategy's run has no operation, so no targets to offer: the points of what is under the
    // pointer.
    if let PickMode::Flow { operation: None, .. } = mode {
        state.prepare.flow.as_ref()?;
        let hint = format!("{GO_TO_HINT} Esc to cancel.");
        return Some(SelectionVm {
            anchors: anchors(),
            ..base(points, PickCursor::Crosshair, GO_TO_TITLE, hint)
        });
    }
    let operation = operation?;
    let name = operation.name.as_str();
    Some(match mode {
        PickMode::Paths { .. } => SelectionVm {
            paths: paths(state, plate, operation, &plate_root),
            ..base(
                offered,
                PickCursor::PointingHand,
                name,
                "Click a path to suppress it, or a faint one to run it again. Esc when done.".to_owned(),
            )
        },
        PickMode::Point { .. } => SelectionVm {
            anchors: anchors(),
            points: targets(state, plate, operation, &plate_root),
            ..base(points, PickCursor::Crosshair, name, point_hint(operation))
        },
        PickMode::Flow { .. } => SelectionVm {
            anchors: anchors(),
            points: targets(state, plate, operation, &plate_root),
            ..base(points, PickCursor::Crosshair, GO_TO_TITLE, flow_hint(operation))
        },
        PickMode::Edges { .. } => SelectionVm {
            edges: edges(state, plate, &plate_root),
            ..base(
                offered,
                PickCursor::PointingHand,
                name,
                "Click edges of the stock or fixtures to trace them, or click one again to drop it. Esc when done.".to_owned(),
            )
        },
        // A corner it offers, else the edge nearest.
        PickMode::Datum { .. } => SelectionVm {
            edges: datum_edges(operation, &plate_root),
            points: datum_corners(operation, &plate_root),
            ..base(
                offered,
                PickCursor::PointingHand,
                name,
                "Click the corner or vertical edge of the stock or part this probing finds. Esc to cancel.".to_owned(),
            )
        },
        PickMode::UsePoint { .. } | PickMode::ModelPoint { .. } => return None,
    })
}

/// What taking a point says: the points of a face, an edge or a model show under the pointer,
/// and ⌘ keeps them while the pointer goes to one.
const POINT_HINT: &str = "Point at a face, an edge or a model and click one of its points; hold ⌘ to keep its points while you move to one. Esc to cancel.";

/// The name of the point `point` of `setup`'s composition, its title while it is picked.
fn on_title(plate: &SetupOutline, point: &GeometryRef) -> String {
    let named = plate.assembly.root.as_ref().and_then(|root| root.find(&point.node_ref())).and_then(|node| {
        let Entity::Point(id) = &point.entity else { return None };
        node.points.iter().find(|held| held.point.id == *id).map(|held| held.point.name.clone())
    });
    named.unwrap_or_default()
}

/// Picking the point `point` of an occurrence's model: its node's frame in the scene, and the library's
/// model it is of; None where the setup cannot place the node or the library has no such model.
fn model_point(
    state: &AppState,
    plate: &SetupOutline,
    point: &GeometryRef,
    plate_root: &Frame3,
) -> Option<SelectOn> {
    let Entity::Point(id) = &point.entity else { return None };
    let root = plate.assembly.root.as_ref()?;
    let node = root.find(&point.node_ref())?;
    let member = root.find(&NodeRef::root(&point.occurrence))?;
    let model = super::model_panel::library_model(state, member)?;
    let frame = plate_root.compose(&node.world?);
    Some(SelectOn::UseModelPoint {
        frame,
        model: model.id.clone(),
        holder: point.node.clone(),
        point: id.clone(),
    })
}

/// The points of the setup the occurrence `id`'s relation or joint can name, in the scene
/// (`NodeOutline::relation_points`): a dot at each.
fn use_points(plate: &SetupOutline, id: &NodeId, root: &Frame3) -> Vec<PickPointVm> {
    plate
        .relation_points(id)
        .into_iter()
        .enumerate()
        .filter_map(|(index, point)| {
            Some(PickPointVm {
                index: u32::try_from(index).ok()?,
                position: root.apply(point.position),
                text: point.name,
                table: point.position,
            })
        })
        .collect()
}

/// Pick on a model's point panel: pressed while a click in the view places the point selected,
/// when a press ends it.
pub(super) fn design_button(state: &AppState, document: &Document) -> ActionVm {
    let picking = document.design.picking;
    let command = Command::Shell(ShellCmd::Design { document: document.id, cmd: DesignCmd::Pick(!picking) });
    action(state, "Pick", command).with_icon(IconId::Crosshair).with_pressed(picking)
}

/// A model's document's view's selecting for its point selected, while it is picked: the point
/// taken is where the point goes, for a model of the user's own.
pub(super) fn design(document: &Document, model: &ModelInfo, picks: &PickTable) -> Option<SelectionVm> {
    let Some(DesignItem::Point { holder, id }) =
        document.design.selection.as_ref().filter(|_| document.design.picking)
    else {
        return None;
    };
    if model.bundled {
        return None;
    }
    let point = model.model.root.at(holder)?.point(id)?;
    let end = Command::Shell(ShellCmd::Design { document: document.id, cmd: DesignCmd::Pick(false) });
    Some(SelectionVm {
        kinds: SelectKinds { points: true, ..SelectKinds::default() },
        anchors: Some(picks.entries.iter().map(|entry| entry.pick).collect()),
        cursor: PickCursor::Crosshair,
        card: Some(SelectCardVm { title: point.name.clone(), hint: POINT_HINT.to_owned() }),
        end: Some(end),
        on: SelectOn::ModelPoint {
            document: document.id,
            model: Box::new(model.model.clone()),
            holder: holder.clone(),
            point: id.clone(),
        },
        ..SelectionVm::select(SelectKinds::default())
    })
}

fn paths(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
    root: &Frame3,
) -> Option<PickPathsVm> {
    let data = state.toolpaths.get(&plate.id)?.ready()?;
    let index = data.parts.iter().position(|parts| parts.operation == operation.id)?;
    let wcs = root.compose(&crate::scene_build::wcs(plate)).moved([0.0, 0.0, PATH_DISPLAY_LIFT]);
    Some(PickPathsVm { data: Arc::clone(data), index, wcs })
}

/// The setup's assembly edges in the scene, but for those of items hidden in the view.
fn edges(state: &AppState, plate: &SetupOutline, root: &Frame3) -> Vec<PickEdgeVm> {
    let hidden = |item: &ItemRef| state.view.hidden.contains(item);
    let visibility = Visibilities::of(&state.view.visibility);
    let mut out = Vec::new();
    // Indexed as the setup lists its edges (`SetupOutline::edges`), which a pick names.
    for (index, edge) in plate.edges().into_iter().enumerate() {
        let owner = &edge.edge.occurrence;
        let row = match plate.is_stock(owner) {
            true => visibility.stock,
            false => visibility.fixtures,
        };
        let shown = row != Visibility::Hide && !hidden(&ItemRef::of_use(&plate.id, owner));
        let (Some(index), true) = (u32::try_from(index).ok(), shown) else { continue };
        let [start, end] = [edge.start, edge.end];
        out.push(PickEdgeVm {
            index,
            start: root.apply(start),
            end: root.apply(end),
            label: edge.label.clone(),
        });
    }
    out
}

/// What a picked start snaps to: the targets its
/// strategy offers on the setup, but for those of fixtures hidden in the view.
fn targets(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
    root: &Frame3,
) -> Vec<PickPointVm> {
    let hidden = |owner: &NodeId| state.view.hidden.contains(&ItemRef::of_use(&plate.id, owner));
    operation
        .snap_points
        .iter()
        .enumerate()
        .filter(|(_, target)| !hidden(&target.owner))
        .filter_map(|(index, target)| {
            let [x, y, _] = target.position;
            // Its name over where it is (`pickedText`).
            let text = format!(
                "{}\nX {}, Y {} mm",
                target.label,
                crate::format::measurement(x),
                crate::format::measurement(y)
            );
            Some(PickPointVm {
                index: u32::try_from(index).ok()?,
                position: root.apply(target.position),
                text,
                table: target.position,
            })
        })
        .collect()
}

/// The corners a probing can probe, in the scene, by their index among its reference targets.
fn datum_corners(operation: &OperationOutline, root: &Frame3) -> Vec<PickPointVm> {
    operation
        .datum_targets
        .iter()
        .enumerate()
        .filter(|(_, target)| target.edge.is_none())
        .filter_map(|(index, target)| {
            Some(PickPointVm {
                index: u32::try_from(index).ok()?,
                position: root.apply(target.position),
                text: target.label.clone(),
                table: target.position,
            })
        })
        .collect()
}

/// The edges a probing can probe, in the scene, by their index among its reference targets.
fn datum_edges(operation: &OperationOutline, root: &Frame3) -> Vec<PickEdgeVm> {
    operation
        .datum_targets
        .iter()
        .enumerate()
        .filter_map(|(index, target)| {
            let [start, end] = target.edge?;
            Some(PickEdgeVm {
                index: u32::try_from(index).ok()?,
                start: root.apply(start),
                end: root.apply(end),
                label: target.label.clone(),
            })
        })
        .collect()
}

/// What a click picks for a probing's start: one of the targets its strategy offers, or a point
/// of what is under the pointer.
fn point_hint(operation: &OperationOutline) -> String {
    let targets = snap_targets(operation.strategy);
    let what = match operation.task {
        // A corner offered is the one probed; another point probes the corner the operation has.
        Some(ProbingTask::Origin) => match corner(operation) {
            Some(corner) => format!(
                "Click the corner to probe, one of the {targets} marked or a point of a face, edge or model (as the {} corner). Its start is set from there.",
                corner.to_lowercase()
            ),
            None => format!(
                "Click the centre to probe, one of the {targets} marked or a point of a face, edge or model. Its start is set from there."
            ),
        },
        Some(ProbingTask::Grid) => {
            format!(
                "Click where the grid starts, one of the {targets} marked or a point of a face, edge or model."
            )
        }
        _ => {
            format!("Click where to touch, one of the {targets} marked or a point of a face, edge or model.")
        }
    };
    format!("{what} Hold ⌘ to keep a face's or an edge's points while you move to one. Esc to cancel.")
}

/// The title of picking the point Jog's Go to moves to (a flow's Position step's Pick).
const GO_TO_TITLE: &str = "Go to Point";

/// What Go to Point says without targets to offer.
const GO_TO_HINT: &str = "Point at a face, an edge or a model and click the point to move the probe to; hold ⌘ to keep its points while you move to one.";

/// What a click picks for an interactive flow's Position step: the point to move the probe to,
/// which a confirm then moves to.
fn flow_hint(operation: &OperationOutline) -> String {
    let targets = snap_targets(operation.strategy);
    format!("Click one of the {targets} marked, or: {} Esc to cancel.", GO_TO_HINT.to_lowercase())
}

/// What a point picked for a probing strategy snaps to.
fn snap_targets(strategy: Option<StrategyId>) -> &'static str {
    match strategy {
        Some(StrategyId::OutsideCorner) => "outer corners",
        Some(StrategyId::InsideCorner) => "inner corners",
        Some(StrategyId::PocketCenter) => "hole centres",
        Some(StrategyId::BossCenter) => "centres",
        _ => "corners and centres",
    }
}

/// The corner an origin routine finds, as its Corner choice names it; None for a centre.
fn corner(operation: &OperationOutline) -> Option<&'static str> {
    let row = operation.params.iter().find(|row| row.key == ParamKey::OriginCorner)?;
    match &row.value {
        ParamValue::Choice(openspindle_ports::ChoiceKey::Target(
            openspindle_ports::ChoiceTarget::Corner(corner),
        )) => Some(super::param_words::corner_label(*corner)),
        _ => None,
    }
}
