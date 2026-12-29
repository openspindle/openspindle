//! Arrange mode (P20): the Move and Lock (Ground) tools, the context menu and Move along,
//! for the selected stock or fixture.

use std::sync::Arc;

use openspindle_app::{
    AppState, ArrangeTarget, ArrangeTool, Command, MoveAlong, PrepareCmd, arrange_target, availability,
};
use openspindle_ports::composition::{
    Entity, GeometryRef, NodeId, NodeOutline, OccurrenceEdit, OccurrenceFlags, box_entity_name,
};
use openspindle_ports::{ItemRef, SetupId, SetupOutline};
use openspindle_scene::Scene;

use super::action;
use crate::IconId;
use crate::scene_build::{SceneMemo, ScenePick, use_bounds, wcs};
use crate::vm::Availability;
use crate::vm::{
    ArrangeTargetVm, ArrangeVm, ChoiceActionVm, MenuEntryVm, MoveAlongVm, SnapPointVm, ToggleVm, axes_label,
};

/// The selected stock or fixture, as arranging takes it, with what the view needs besides.
struct Target<'a> {
    index: usize,
    plate: &'a SetupOutline,
    /// The occurrence it moves.
    item: NodeId,
    name: String,
    fixed: Option<String>,
    /// Whether a fixture is grounded; None for what is never grounded.
    locked: Option<bool>,
}

/// The one stock or fixture selected on the selected setup, as the app finds it; none for
/// anything else.
fn target(state: &AppState) -> Option<Target<'_>> {
    let ArrangeTarget { setup: plate, item, fixed, locked } = arrange_target(state)?;
    let outline = &state.workspace.outline;
    let index = outline.setups.iter().position(|candidate| candidate.id == plate)?;
    let plate = outline.setups.get(index)?;
    let name = match plate.is_stock(&item) {
        true => "Stock".to_owned(),
        false => plate.use_node(item.as_str())?.name.clone(),
    };
    Some(Target { index, plate, item, name, fixed, locked })
}

/// Whether Move is on for an item that can move.
fn moving(state: &AppState, target: &Target<'_>) -> bool {
    state.prepare.arrange == ArrangeTool::Move && target.fixed.is_none()
}

fn arrange(tool: ArrangeTool) -> Command {
    Command::Prepare(PrepareCmd::Arrange(tool))
}

/// The Move tool (M): on while Move is on for an item that can move.
pub(super) fn move_tool(state: &AppState) -> ToggleVm {
    let movable = availability(state, &arrange(ArrangeTool::Move));
    let pressed = movable.allowed && state.prepare.arrange == ArrangeTool::Move;
    let command = match pressed {
        true => arrange(ArrangeTool::None),
        false => arrange(ArrangeTool::Move),
    };
    let mut action = action(state, "Move (M)", command)
        .with_icon(IconId::Move)
        .with_tooltip(
            "Drag the selected fixture, stock or part, or click one of its points and then another.",
        )
        .with_pressed(pressed);
    if !movable.allowed {
        action.availability = movable.into();
    }
    ToggleVm { hint: None, label: "Move".to_owned(), on: Some(pressed), action }
}

/// The Ground tool (L): grounds or ungrounds the selected fixture; locking the one being moved ends
/// Move.
pub(super) fn lock_tool(state: &AppState) -> ToggleVm {
    let target = target(state);
    let locked = target.as_ref().and_then(|target| target.locked).unwrap_or(false);
    let label = |verb: &str| format!("{verb} (L)");
    let lockable = target
        .as_ref()
        .and_then(|target| Some((target.plate.id.clone(), target.item.clone(), target.locked?)));
    let mut toggle = match lockable {
        Some((plate, fixture, locked)) => fixture_lock(state, &plate, &fixture, locked, label),
        None => {
            let reason = match &target {
                None => "Select a fixture to ground it.".to_owned(),
                Some(target) => target.fixed.clone().unwrap_or_else(|| "Only fixtures ground.".to_owned()),
            };
            let mut toggle = lock_toggle(state, false, label, arrange(ArrangeTool::None));
            toggle.action.availability = Availability::unavailable(reason);
            toggle
        }
    };
    let ends_move =
        !locked && target.as_ref().is_some_and(|target| target.locked.is_some() && moving(state, target));
    if ends_move {
        toggle.action.then.push(arrange(ArrangeTool::None));
    }
    toggle
}

/// `fixture` on `setup`'s lock: what `lock_toggle` makes of locking or unlocking it.
pub(super) fn fixture_lock(
    state: &AppState,
    plate: &SetupId,
    fixture: &NodeId,
    locked: bool,
    label: impl FnOnce(&str) -> String,
) -> ToggleVm {
    let flags = OccurrenceFlags { grounded: Some(!locked), ..OccurrenceFlags::default() };
    let edit = OccurrenceEdit::Flags { id: fixture.clone(), flags };
    lock_toggle(state, locked, label, super::prepare_tree::occurrence_edit(plate, edit))
}

/// A fixture's lock (`Toggle`), the one shape the tree, the inspector and the Lock tool draw:
/// "Grounded" (its menu item, checked while grounded) and its button, labelled by `label` from its
/// verb ("Ground", "Unground"), with one icon, pressed while grounded, emitting `command`.
fn lock_toggle(
    state: &AppState,
    locked: bool,
    label: impl FnOnce(&str) -> String,
    command: Command,
) -> ToggleVm {
    let (verb, tooltip) = match locked {
        true => ("Unground", "Let the fixture move again."),
        false => ("Ground", "Fix the fixture in place."),
    };
    let icon = IconId::Lock;
    let action =
        action(state, label(verb), command).with_icon(icon).with_tooltip(tooltip).with_pressed(locked);
    ToggleVm { label: "Grounded".to_owned(), on: Some(locked), action, hint: None }
}

pub(super) fn vm(state: &AppState, _scene: &Arc<Scene>, memo: &SceneMemo) -> ArrangeVm {
    let prepare = &state.prepare;
    let axes = prepare.move_along;
    let along = |value: MoveAlong, shortcut: Option<&'static str>| MoveAlongVm {
        axes: value,
        shortcut,
        choice: ChoiceActionVm {
            selected: axes == value,
            action: action(state, axes_label(value), Command::Prepare(PrepareCmd::MoveAlong(value))),
        },
    };
    ArrangeVm {
        target: target(state).map(|target| target_vm(state, memo, &target)),
        axes,
        move_along: vec![
            along(MoveAlong::Xy, None),
            along(MoveAlong::X, Some("X")),
            along(MoveAlong::Y, Some("Y")),
            along(MoveAlong::Z, Some("Z")),
            along(MoveAlong::Xyz, None),
        ],
        move_along_label: "Move Along",
        snap: ToggleVm {
            hint: None,
            label: "Snap to Points".to_owned(),
            on: Some(prepare.snap),
            action: action(
                state,
                "Snap to Points",
                Command::Prepare(PrepareCmd::SnapToPoints(!prepare.snap)),
            ),
        },
        clear: (!prepare.selection.is_empty()).then_some(Command::Prepare(PrepareCmd::ClearSelection)),
        end_move: arrange(ArrangeTool::None),
        outline: Arc::clone(&state.workspace.outline),
    }
}

/// The target's view model.
fn target_vm(state: &AppState, memo: &SceneMemo, target: &Target<'_>) -> ArrangeTargetVm {
    let prepare = &state.prepare;
    let plate = target.plate;
    let moving = moving(state, target);
    // Its occurrence, which its solids pick.
    let pick = memo.picks().id(&ScenePick::of_use(&plate.id, target.item.as_str()));
    let bounds = use_bounds(plate, target.item.as_str());
    let tool = |toggle: ToggleVm, key: &str| MenuEntryVm::toggle(toggle).with_shortcut(Some(key.to_owned()));
    let lock = target.locked.map(|_| tool(lock_tool(state), "L"));
    let tools = std::iter::once(tool(move_tool(state), "M")).chain(lock).collect();
    let hidden = plate
        .fixtures()
        .iter()
        .map(|fixture| fixture.node.occurrence.clone())
        .filter(|fixture| state.view.is_hidden(&ItemRef::of_use(&plate.id, fixture)))
        .collect::<Vec<NodeId>>();
    ArrangeTargetVm {
        setup: plate.id.clone(),
        item: target.item.clone(),
        name: target.name.clone(),
        movable: match &target.fixed {
            Some(fixed) => Availability::unavailable(fixed.clone()),
            None => Availability::allowed(),
        },
        moving,
        tools,
        pick,
        offset_x: memo.layout().get(target.index).map_or(0.0, |layout| layout.offset_x()),
        bounds: bounds.unwrap_or_default(),
        outline: Arc::clone(&state.workspace.outline),
        setup_index: target.index,
        snaps: snap_points(plate).into_iter().chain(design_points(plate, memo)).collect(),
        hidden,
        snap: prepare.snap,
        axes: prepare.move_along,
    }
}

/// The corners and centre of the design's cuts on its work plane, points of its work origin; none
/// before its toolpath is ready.
fn design_points(plate: &SetupOutline, memo: &SceneMemo) -> Vec<SnapPointVm> {
    let Some(extent) = memo.design_extent(&plate.id) else { return Vec::new() };
    let Some(origin) = plate.assembly.wcs.clone() else { return Vec::new() };
    let frame = wcs(plate);
    let at = |fx: f64, fy: f64| {
        frame.apply([
            extent.min[0] + (extent.max[0] - extent.min[0]) * fx,
            extent.min[1] + (extent.max[1] - extent.min[1]) * fy,
            0.0,
        ])
    };
    let point = |name: &str, position: [f64; 3]| SnapPointVm {
        owner: origin.clone(),
        key: format!("toolpath/{name}"),
        label: format!("Toolpath · {name}"),
        position,
        anchor: false,
    };
    vec![
        point("front left", at(0.0, 0.0)),
        point("front right", at(1.0, 0.0)),
        point("back left", at(0.0, 1.0)),
        point("back right", at(1.0, 1.0)),
        point("center", at(0.5, 0.5)),
    ]
}

/// The named points of `node` and of its occurrence's nodes below it, each "{name} · {point}".
fn named_points(node: &NodeOutline, name: &str, out: &mut Vec<SnapPointVm>) {
    for held in &node.points {
        out.push(SnapPointVm {
            owner: node.node.occurrence.clone(),
            key: GeometryRef::new(&node.node, Entity::point(&held.point.id)).key(),
            label: format!("{name} · {}", held.point.name),
            position: held.point.position,
            anchor: false,
        });
    }
    for child in node.children.iter().filter(|child| child.node.occurrence == node.node.occurrence) {
        named_points(child, name, out);
    }
}

/// Whether an occurrence draws something: a node of its own has a mesh.
fn draws(node: &NodeOutline) -> bool {
    node.mesh.is_some()
        || node.children.iter().filter(|child| child.node.occurrence == node.node.occurrence).any(draws)
}

/// Every point of the setup's assembly a move lines up by, as its node tree has them: the named
/// points of its machine's bed and of each other occurrence on the machine that draws something, the
/// stock's body entities (its box's corners, edge middles and face centres), the work origin,
/// and the machine's stored anchors, where the views mark them.
pub(crate) fn snap_points(plate: &SetupOutline) -> Vec<SnapPointVm> {
    let Some(root) = plate.assembly.root.as_ref() else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(bed) = plate.bed.as_ref().and_then(|bed| root.find(bed)) {
        named_points(bed, &bed.name, &mut out);
    }
    let roles = [&plate.assembly.wcs, &plate.assembly.stock, &plate.assembly.part];
    let own = |member: &&NodeOutline| {
        let id = &member.node.occurrence;
        !plate.is_machine(id) && !roles.iter().any(|role| role.as_ref() == Some(id))
    };
    for member in root.uses().into_iter().filter(own).filter(|member| !member.suppressed && draws(member)) {
        named_points(member, &member.name, &mut out);
    }
    if let Some(stock) = plate.stock_node() {
        out.extend(stock.body_points().into_iter().map(|point| {
            let what = box_entity_name(&point.point.entity).unwrap_or_else(|| point.point.entity.to_string());
            SnapPointVm {
                owner: stock.node.occurrence.clone(),
                key: point.point.key(),
                label: format!("Stock · {what}"),
                position: point.position,
                anchor: false,
            }
        }));
    }
    if let Some((wcs, origin)) = plate.wcs_node().and_then(|wcs| Some((wcs, wcs.origin?))) {
        out.push(SnapPointVm {
            owner: wcs.node.occurrence.clone(),
            key: GeometryRef::new(&wcs.node, Entity::Origin).key(),
            label: wcs.name.clone(),
            position: origin,
            anchor: false,
        });
    }
    if let Some(table) = plate.table.as_ref() {
        out.extend(plate.assembly.anchors.iter().map(|anchor| SnapPointVm {
            owner: root.node.occurrence.clone(),
            key: GeometryRef::new(table, Entity::point(&anchor.id)).key(),
            label: anchor.name.clone(),
            position: anchor.table_position,
            anchor: true,
        }));
    }
    out
}
