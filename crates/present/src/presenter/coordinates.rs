//! A setup's Coordinates, after its operations: its work origin, the positions the project keeps
//! by name (each renamed in place, gone to and removed), then the machine's (where it is, its work
//! offset and the anchors read from it), where Set Work Offset Here opens the Set Work Offset
//! dialog at where it is and at an anchor. Every value reads relative to the
//! setup's WCS, from the frame its composition places (`SetupOutline::wcs`); an anchor's X and Y
//! only, as the machine stores it. The points of the machine's model are its model's, in its own
//! Coordinates.

use openspindle_app::{AppState, Command, DeviceCmd, Dialog, MachineCmd, PrepareCmd, SelectMode, ShellCmd};
use openspindle_ports::composition::{Entity, GeometryRef, NodeOutline};
use openspindle_ports::{
    CoordinateItem, Edit, ItemRef, SavedPositionId, SavedPositionOutline, SetupId, SetupOutline,
};

use super::action;
use crate::IconId;
use crate::scene_build::CoordinateMark;
use crate::vm::{
    ActionVm, MenuEntryVm, RowId, SelectVm, TextFieldVm, TreeActionVm, TreeGroupVm, TreeItemVm, TreeNodeVm,
    TreeValueVm, XyzVm,
};

/// The Coordinates of `setup`, as the search `query` finds them; all of them while `all` (the
/// setup matches by its own words).
pub(super) fn vm(state: &AppState, plate: &SetupOutline, query: &str, all: bool) -> TreeNodeVm {
    let all = all || hits(query, "Coordinates");
    let mut children = vec![work_origin(state, plate, query, all)];
    let outline = &state.workspace.outline;
    children.extend(
        outline.saved_positions.iter().map(|coordinate| stored(state, plate, coordinate, query, all)),
    );
    children.push(machine_group(state, plate, query, all));
    let mut group = TreeGroupVm::new(RowId::coordinates(&plate.id), IconId::LocateFixed, "Coordinates");
    group.shown = all || children.iter().any(TreeNodeVm::shown);
    group.children = children;
    TreeNodeVm::group(group)
}

/// The "Machine" group: where the machine is, its work offset and the anchors read from it.
fn machine_group(state: &AppState, plate: &SetupOutline, query: &str, all: bool) -> TreeNodeVm {
    let connected = state.machine.snapshot.connection.device.is_some();
    let all = all || hits(query, "Machine");
    let mut points = vec![
        live(state, plate, CoordinateItem::Machine, IconId::Crosshair, "Machine Position", query, all),
        live(state, plate, CoordinateItem::WorkOffset, IconId::Axis3d, "Work Offset (G54)", query, all),
    ];
    if connected {
        points.extend(anchors(state, plate, query, all));
    }
    let read =
        action(state, "Read Anchors", Command::Machine(MachineCmd::ReadAnchors)).with_icon(IconId::RefreshCw);
    let mut group = TreeGroupVm::new(RowId::machine_coordinates(&plate.id), IconId::Cpu, "Machine");
    group.menu = vec![MenuEntryVm::action(menu_item(&read, "Read Anchors"))];
    group.actions = vec![TreeActionVm::Action(read)];
    group.shown = all || points.iter().any(TreeNodeVm::shown);
    group.children = points;
    TreeNodeVm::group(group)
}

/// Whether `text` holds the search `query` (lower case); true without one.
fn hits(query: &str, text: &str) -> bool {
    query.is_empty() || text.to_lowercase().contains(query)
}

/// `coordinate`'s row on `setup`, with its value relative to the setup's WCS (blank where that is
/// not known) and what it does, at its end while it is hovered and in its menu.
fn live(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: CoordinateItem,
    icon: IconId,
    label: &str,
    query: &str,
    all: bool,
) -> TreeNodeVm {
    let (selected, select) = selection(state, &plate.id, coordinate.clone());
    let mut item = TreeItemVm::new(RowId::coordinate(&plate.id, &coordinate), icon, label);
    item.value = wcs_value(state, plate, &coordinate).map(TreeValueVm::Axes);
    if let Some(does) = row_action(state, &coordinate) {
        item.menu = vec![MenuEntryVm::action(menu_item(&does, &does.label))];
        item.actions = vec![TreeActionVm::Action(does)];
    }
    item.selected = selected;
    item.select = Some(select);
    item.shown = all || hits(query, label);
    TreeNodeVm::item(item)
}

/// What `coordinate`'s row does: an anchor and where the machine is open Set Work Offset there,
/// which writes the machine's work offset once the user sets it. None for the other rows, and
/// while the machine reports no position.
fn row_action(state: &AppState, coordinate: &CoordinateItem) -> Option<ActionVm> {
    let snapshot = &state.machine.snapshot;
    let at = match coordinate {
        CoordinateItem::Anchor(id) => {
            let read = snapshot.anchors.value.as_ref()?;
            let anchor = read.anchors.iter().find(|anchor| anchor.id == *id)?;
            [anchor.x, anchor.y]
        }
        CoordinateItem::Machine => {
            let at = snapshot.telemetry.as_ref()?.machine?;
            [at.x, at.y]
        }
        _ => return None,
    };
    let open = Command::Shell(ShellCmd::OpenDialog(Dialog::SetWorkOffset));
    let mut set = action(state, "Set Work Offset Here", open).with_icon(IconId::Pin);
    set.then.push(Command::Device(DeviceCmd::OriginAt(at)));
    Some(set)
}

/// Whether `coordinate` of `setup` is selected, and what a click on its row sends: the setup
/// and it alone selected.
fn selection(state: &AppState, plate: &SetupId, coordinate: CoordinateItem) -> (bool, SelectVm) {
    let item = ItemRef::Coordinate { setup: plate.clone(), coordinate };
    let selected =
        state.workspace.outline.selected.as_ref() == Some(plate) && state.prepare.selection.contains(&item);
    let commands = vec![
        Command::Edit(Edit::SelectSetup(Some(plate.clone()))),
        Command::Prepare(PrepareCmd::Select { items: vec![item], mode: SelectMode::Replace }),
    ];
    (selected, SelectVm::new(commands))
}

/// The coordinates and model points of the selected setup that have a place on its bed, as the
/// view marks them: only the selected ones; none on the other pages.
pub(super) fn scene_marks(state: &AppState) -> Vec<CoordinateMark> {
    let outline = &state.workspace.outline;
    let plate = outline.selected_setup().filter(|_| state.shell.preparing());
    let Some(plate) = plate else { return Vec::new() };
    let snapshot = &state.machine.snapshot;
    let mut shown = vec![
        (CoordinateItem::Machine, "Machine Position"),
        (CoordinateItem::WorkOffset, "Work Offset (G54)"),
        (CoordinateItem::WorkOrigin, "Work Origin"),
    ];
    if snapshot.connection.device.is_some()
        && let Some(read) = &snapshot.anchors.value
    {
        shown.extend(
            read.anchors
                .iter()
                .map(|anchor| (CoordinateItem::Anchor(anchor.id.clone()), anchor.name.as_str())),
        );
    }
    shown.extend(
        outline
            .saved_positions
            .iter()
            .map(|stored| (CoordinateItem::Saved(stored.id.clone()), stored.name.as_str())),
    );
    let mut marks: Vec<CoordinateMark> = shown
        .into_iter()
        .filter_map(|(coordinate, _)| {
            let item = ItemRef::Coordinate { setup: plate.id.clone(), coordinate: coordinate.clone() };
            if !state.prepare.selection.contains(&item) {
                return None;
            }
            let at = table_position(state, plate, &coordinate)?;
            Some(CoordinateMark { setup: plate.id.clone(), at, selected: true })
        })
        .collect();
    // A point of a model is marked while it is selected.
    marks.extend(state.prepare.selection.iter().filter_map(|item| match item {
        ItemRef::Point { setup: of, point } if *of == plate.id => {
            let at = point_position(plate.assembly.root.as_ref()?, point)?;
            Some(CoordinateMark { setup: plate.id.clone(), at, selected: true })
        }
        _ => None,
    }));
    marks
}

/// Where the point `point` of a node under `root` is on the bed; None where the setup does not
/// place it.
pub(super) fn point_position(root: &NodeOutline, point: &GeometryRef) -> Option<[f64; 3]> {
    let node = find(root, &point.node_ref())?;
    match &point.entity {
        Entity::Origin => node.origin,
        Entity::Point(id) => {
            node.points.iter().find(|held| held.point.id == *id).map(|held| held.point.position)
        }
        Entity::Face(_) | Entity::Edge(_) | Entity::Vertex(_) => None,
    }
}

/// The node `node` at or under `root`.
pub(super) fn find<'a>(
    root: &'a NodeOutline,
    node: &openspindle_ports::composition::NodeRef,
) -> Option<&'a NodeOutline> {
    if root.node == *node {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, node))
}

/// What `coordinate`'s row and panel show of where it is relative to `setup`'s WCS: an anchor's X
/// and Y only, as the machine stores it; nothing for the work origin, which the others are
/// relative to.
pub(super) fn wcs_value(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: &CoordinateItem,
) -> Option<XyzVm> {
    let [x, y, z] = wcs_position(state, plate, coordinate)?;
    match coordinate {
        CoordinateItem::WorkOrigin => None,
        CoordinateItem::Anchor(_) => Some(XyzVm::xy([x, y])),
        _ => Some(xyz([x, y, z])),
    }
}

/// Where `coordinate` is relative to `setup`'s WCS: its place on the bed, in the frame the setup's
/// composition gives the work origin (`Frame3::local`). None for a position not known, or while
/// the WCS is not placed.
pub(super) fn wcs_position(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: &CoordinateItem,
) -> Option<[f64; 3]> {
    Some(plate.wcs?.local(table_position(state, plate, coordinate)?))
}

/// Where `coordinate` is in `setup`'s table coordinates: its machine position where the setup's
/// table is on the machine (`machine_table`), as the view draws the machine's tool. An anchor,
/// which has no Z, lies on the table as the setup's anchor of that id does. None for a position not
/// known, or until the setup's table is known on the machine.
pub(super) fn table_position(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: &CoordinateItem,
) -> Option<[f64; 3]> {
    let outline = &state.workspace.outline;
    let snapshot = &state.machine.snapshot;
    let telemetry = snapshot.telemetry.as_ref().filter(|_| snapshot.connection.device.is_some());
    let table = plate.assembly.machine_table;
    let on_table = |machine: [f64; 3]| table?.from_machine(machine);
    match coordinate {
        CoordinateItem::Machine => {
            let p = telemetry?.machine?;
            on_table([p.x, p.y, p.z])
        }
        CoordinateItem::WorkOffset => {
            let p = telemetry?.work_origin?;
            on_table([p.x, p.y, p.z])
        }
        CoordinateItem::WorkOrigin => Some(plate.wcs?.origin),
        CoordinateItem::Anchor(id) => {
            let read = snapshot.connection.device.as_ref().and(snapshot.anchors.value.as_ref())?;
            let anchor = read.anchors.iter().find(|anchor| anchor.id == *id)?;
            let z = plate.assembly.anchors.iter().find(|anchor| anchor.id == *id)?.table_position[2];
            let [x, y, _] = table?.frame.local([anchor.x, anchor.y, 0.0]);
            Some([x, y, z])
        }
        CoordinateItem::Saved(id) => {
            let stored = outline.saved_positions.iter().find(|stored| stored.id == *id)?;
            on_table(stored.machine)
        }
    }
}

/// The setup's work origin in machine coordinates: X and Y where the table's place on the machine
/// is known (the anchors read from it, `machine_table`), Z where its height is too (its tool
/// setter's reading); nothing taken from the machine's work offset.
pub(super) fn work_origin_machine(plate: &SetupOutline) -> Option<(f64, f64, Option<f64>)> {
    let table = plate.assembly.machine_table?;
    let [x, y, z] = table.frame.apply(plate.wcs?.origin);
    Some((x, y, table.z_known().then_some(z)))
}

/// The setup's work origin: the origin of its WCS.
fn work_origin(state: &AppState, plate: &SetupOutline, query: &str, all: bool) -> TreeNodeVm {
    live(state, plate, CoordinateItem::WorkOrigin, IconId::Axis3d, "Work Origin", query, all)
}

/// The machine's own anchors as it last read them, by their names.
fn anchors(state: &AppState, plate: &SetupOutline, query: &str, all: bool) -> Vec<TreeNodeVm> {
    let Some(read) = &state.machine.snapshot.anchors.value else {
        return Vec::new();
    };
    read.anchors
        .iter()
        .map(|anchor| {
            let coordinate = CoordinateItem::Anchor(anchor.id.clone());
            live(state, plate, coordinate, IconId::Waypoints, &anchor.name, query, all)
        })
        .collect()
}

/// What a coordinate the project keeps does: its name field, Go to and Remove.
pub(super) struct StoredActions {
    pub(super) rename: TextFieldVm,
    pub(super) go_to: ActionVm,
    pub(super) remove: ActionVm,
}

pub(super) fn stored_actions(state: &AppState, coordinate: &SavedPositionOutline) -> StoredActions {
    let name = &coordinate.name;
    StoredActions {
        rename: TextFieldVm::saved_position_name(coordinate.id.clone(), name.clone()),
        go_to: action(state, format!("Go to {name}"), go_to(coordinate.id.clone()))
            .with_icon(IconId::Move)
            .with_tooltip("Moves over it at the clearance height."),
        remove: action(state, format!("Remove {name}"), remove(coordinate.id.clone())).with_icon(IconId::X),
    }
}

/// A coordinate the project keeps: its name and value relative to `setup`'s WCS, Go to, Rename
/// and Remove at its end while it is hovered, and in its menu.
fn stored(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: &SavedPositionOutline,
    query: &str,
    all: bool,
) -> TreeNodeVm {
    let name = &coordinate.name;
    let item = CoordinateItem::Saved(coordinate.id.clone());
    let value = wcs_position(state, plate, &item).map(xyz);
    let (selected, select) = selection(state, &plate.id, item.clone());
    let actions = stored_actions(state, coordinate);
    let mut node = TreeItemVm::new(RowId::coordinate(&plate.id, &item), IconId::LocateFixed, name.clone());
    node.value = value.map(TreeValueVm::Axes);
    node.actions = vec![
        TreeActionVm::Action(actions.go_to.clone()),
        TreeActionVm::Rename(format!("Rename {name}")),
        TreeActionVm::Action(actions.remove.clone()),
    ];
    node.menu = vec![
        MenuEntryVm::action(menu_item(&actions.go_to, "Go to")),
        MenuEntryVm::Rename("Rename".to_owned()),
        MenuEntryVm::Separator,
        MenuEntryVm::action(menu_item(&actions.remove, "Remove")),
    ];
    node.rename = Some(actions.rename);
    node.selected = selected;
    node.select = Some(select);
    node.shown = all || hits(query, name);
    TreeNodeVm::item(node)
}

/// `action` as its row's menu item says it.
fn menu_item(action: &ActionVm, label: &str) -> ActionVm {
    ActionVm { label: label.to_owned(), icon: None, ..action.clone() }
}

/// Go to: up to the clearance height and over the saved position, on the device it was saved on
/// only (the app's check).
fn go_to(coordinate: SavedPositionId) -> Command {
    Command::Prepare(PrepareCmd::GoToCoordinate(coordinate))
}

fn remove(coordinate: SavedPositionId) -> Command {
    Command::Edit(Edit::SavedPositionRemove { position: coordinate })
}

fn xyz(at: [f64; 3]) -> XyzVm {
    XyzVm::of(at)
}
