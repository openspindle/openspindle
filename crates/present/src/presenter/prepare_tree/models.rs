//! A setup's Models in the tree: the machine and the occurrences on it, each as its relation puts
//! it, with what every occurrence row has (its eye, Open, Lock, Remove, Rename).

use super::super::action;
use super::super::model_tree::{NodeInput, OccurrenceRows, composition_node, hits, occurrences_under, uses};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, BadgeVm, MenuEntryVm, RowId, SelectVm, TextFieldVm, ToggleVm, TreeActionVm, TreeGroupVm,
    TreeItemVm, TreeNodeVm,
};
use openspindle_app::{AppState, Command, Dialog, DocumentSubject, Page, ShellCmd};
use openspindle_ports::composition::{GeometryRef, NodeId, NodeOutline, OccurrenceEdit, OccurrenceFlags};
use openspindle_ports::{Edit, ItemRef, SetupFolder, SetupId, SetupOutline};

use super::*;

/// What selecting the node `node` of `setup`'s composition selects: the node itself, as the views
/// select it.
pub(super) fn node_ref(plate: &SetupOutline, node: &NodeOutline) -> ItemRef {
    ItemRef::Node { setup: plate.id.clone(), node: node.node.clone() }
}

/// How the nodes of `setup`'s composition select: each as `node_ref`, the points as themselves,
/// on the selected setup.
pub(super) struct Selecting<'a> {
    state: &'a AppState,
    plate: &'a SetupOutline,
    plate_selected: bool,
}

impl Selecting<'_> {
    fn item(&self, item: ItemRef) -> (bool, SelectVm) {
        let selected = self.plate_selected && self.state.prepare.selection.contains(&item);
        (selected, select_items(&self.plate.id, vec![item]))
    }

    fn node(&self, node: &NodeOutline) -> (bool, SelectVm) {
        self.item(node_ref(self.plate, node))
    }

    fn point(&self, point: &GeometryRef) -> (bool, SelectVm) {
        self.item(ItemRef::Point { setup: self.plate.id.clone(), point: point.clone() })
    }
}

/// The setup's "Models": the machine, then the occurrences on it, each with what is under it, as their
/// relations put them (the work origin under what it is on), each with its Coordinates and the
/// models it is made of. Its eye shows or hides the fixtures; its Add adds one.
pub(super) fn models_group(
    state: &AppState,
    query: &str,
    plate: &SetupOutline,
    plate_selected: bool,
    all: bool,
) -> TreeNodeVm {
    let owner = &plate.label;
    let id = &plate.id;
    let all = all || hits(query, "Models");
    let selecting = Selecting { state, plate, plate_selected };
    let (node, point) =
        (|node: &NodeOutline| selecting.node(node), |point: &GeometryRef| selecting.point(point));
    let input = NodeInput {
        setup: id,
        query,
        wcs: plate.wcs,
        wcs_use: plate.assembly.wcs.as_ref(),
        node: &node,
        point: &point,
    };
    let rows = SetupOccurrences { state, plate, input: &input, labels: labels(plate) };
    let mut items = Vec::new();
    let mut models = 0;
    if let Some(machine) = &plate.assembly.root {
        models = uses(machine).iter().filter(|member| !plate.is_wcs(&member.node.occurrence)).count();
        // The machine, then what is on it beside it rather than inside its row.
        let decorate =
            |item: &mut TreeItemVm| occurrence_item(state, plate, machine, &rows.label(machine), item);
        items.push(composition_node(machine, &rows.label(machine), &input, all, &decorate, None));
        items.extend(occurrences_under(machine).map(|member| rows.occurrence_row(member, all)));
    }
    let fixture_items: Vec<ItemRef> =
        plate.fixtures().iter().map(|fixture| ItemRef::of_use(id, &fixture.node.occurrence)).collect();
    let add = action(
        state,
        format!("Add Fixture to {owner}"),
        Command::Shell(ShellCmd::OpenDialog(Dialog::Models(Some(id.clone())))),
    )
    .with_icon(IconId::Plus);
    let fixtures_name = format!("fixtures of {owner}");
    let selection = folder_item(id, SetupFolder::Models);
    let mut group = TreeGroupVm::new(RowId::models(id), IconId::Boxes, "Models");
    group.count = Some(BadgeVm::count(models, "model", "models"));
    group.eye = Some(eye(state, fixture_items.clone(), &fixtures_name));
    group.menu = vec![
        entry(&add, "Add Fixture…"),
        MenuEntryVm::Separator,
        MenuEntryVm::action(show_all(state, fixture_items, &fixtures_name).item),
    ];
    group.actions = vec![TreeActionVm::Action(add)];
    group.selected = plate_selected && state.prepare.selection.contains(&selection);
    group.select = Some(select_items(id, vec![selection]));
    group.shown = all || items.iter().any(TreeNodeVm::shown);
    group.children = items;
    TreeNodeVm::group(group)
}

/// Each occurrence's name as the tree shows it, in the tree's order: a second of a name is "… 2".
pub(super) fn labels(plate: &SetupOutline) -> Vec<(NodeId, String)> {
    let mut seen: Vec<&str> = Vec::new();
    let mut labels: Vec<(NodeId, String)> = Vec::new();
    for member in plate.assembly.root.as_ref().map(uses).unwrap_or_default() {
        seen.push(&member.name);
        let label = match seen.iter().filter(|name| **name == member.name).count() {
            1 => member.name.clone(),
            n => format!("{} {n}", member.name),
        };
        labels.push((member.node.occurrence.clone(), label));
    }
    labels
}

/// The rows of a setup's occurrences, each with what its occurrence has and the occurrences under it.
pub(super) struct SetupOccurrences<'a> {
    state: &'a AppState,
    plate: &'a SetupOutline,
    input: &'a NodeInput<'a>,
    labels: Vec<(NodeId, String)>,
}

impl SetupOccurrences<'_> {
    /// The name the tree shows `member` by (`labels`).
    fn label(&self, member: &NodeOutline) -> String {
        let found = self.labels.iter().find(|(id, _)| *id == member.node.occurrence);
        found.map_or_else(|| member.name.clone(), |(_, label)| label.clone())
    }
}

impl OccurrenceRows for SetupOccurrences<'_> {
    fn occurrence_row(&self, member: &NodeOutline, all: bool) -> TreeNodeVm {
        let label = self.label(member);
        let decorate = |item: &mut TreeItemVm| occurrence_item(self.state, self.plate, member, &label, item);
        composition_node(member, &label, self.input, all, &decorate, Some(self))
    }
}

/// What an occurrence's root has in the tree besides its node, the same for every occurrence: its eye, Open,
/// Lock and Remove, and Rename in place; each refused where it cannot be done here. The work
/// origin, a point rather than a model, has no eye and opens nothing.
pub(super) fn occurrence_item(
    state: &AppState,
    plate: &SetupOutline,
    member: &NodeOutline,
    label: &str,
    item: &mut TreeItemVm,
) {
    let id = &plate.id;
    let use_id = &member.node.occurrence;
    let machine = plate.assembly.root.as_ref().is_some_and(|root| root.node.occurrence == *use_id);
    let wcs = plate.is_wcs(use_id);
    let rename = MenuEntryVm::Rename("Rename".to_owned());
    let lock = lock(state, id, member, label);
    let lock = match machine {
        true => ToggleVm { action: lock.action.refused_for(Some("The machine never moves.")), ..lock },
        false => lock,
    };
    let remove = match plate.is_stock(use_id) {
        true => action(
            state,
            format!("Remove {label}"),
            Command::Edit(Edit::SetupStockRemove { setup: id.clone() }),
        ),
        false => action(
            state,
            format!("Remove {label}"),
            occurrence_edit(id, OccurrenceEdit::Remove { id: use_id.clone() }),
        ),
    }
    .with_icon(IconId::X);
    let refusal = if machine {
        Some("The setup is on its machine.".to_owned())
    } else if wcs {
        Some("The setup keeps its work origin.".to_owned())
    } else if plate.assembly.part.as_ref() == Some(use_id) {
        Some("The part comes with its program.".to_owned())
    } else if member.grounded {
        Some(format!("{label} is grounded. Unground it to remove it."))
    } else {
        None
    };
    let remove = remove.refused_for(refusal.as_deref());
    let mut actions = Vec::new();
    let mut menu = Vec::new();
    if !wcs {
        let open = open_model(state, member, label);
        let eye = eye(state, vec![ItemRef::of_use(id, use_id)], label);
        menu.extend([entry(&open, "Open"), MenuEntryVm::Separator, MenuEntryVm::action(eye.item.clone())]);
        actions.push(TreeActionVm::Action(open));
        item.eye = Some(eye);
    }
    menu.push(MenuEntryVm::toggle(ToggleVm { label: "Grounded".to_owned(), ..lock.clone() }));
    menu.extend([MenuEntryVm::Separator, rename, MenuEntryVm::Separator, entry(&remove, "Remove")]);
    actions.extend([TreeActionVm::Toggle(lock), TreeActionVm::Action(remove)]);
    item.rename = Some(TextFieldVm::use_name(id.clone(), use_id.clone(), member.name.clone()));
    item.actions = actions;
    item.menu = menu;
}

/// An edit of `setup`'s uses.
pub(in crate::presenter) fn occurrence_edit(plate: &SetupId, edit: OccurrenceEdit) -> Command {
    Command::Edit(Edit::Occurrence { setup: plate.clone(), edit: Box::new(edit), model: None })
}

/// The Grounded toggle of the occurrence `member` named `label`: on while it is grounded.
pub(super) fn lock(state: &AppState, plate: &SetupId, member: &NodeOutline, label: &str) -> ToggleVm {
    let locked = member.grounded;
    let (verb, tooltip, icon) = match locked {
        true => ("Unground", "Let it move again.", IconId::Lock),
        false => ("Ground", "Fix it in place.", IconId::LockOpen),
    };
    let flags = OccurrenceFlags { grounded: Some(!locked), ..OccurrenceFlags::default() };
    let edit = OccurrenceEdit::Flags { id: member.node.occurrence.clone(), flags };
    let action = action(state, format!("{verb} {label}"), occurrence_edit(plate, edit))
        .with_icon(icon)
        .with_tooltip(tooltip)
        .with_pressed(locked);
    ToggleVm { label: "Grounded".to_owned(), on: Some(locked), action, hint: None }
}

/// "Open Low Profile Vise": the document of the model the occurrence `member` is an occurrence of: the Models
/// library's of its name (the user's own before the app's, as setups find them), else of its id;
/// refused where the library has neither.
pub(super) fn open_model(state: &AppState, member: &NodeOutline, label: &str) -> ActionVm {
    let model = super::super::model_panel::library_model(state, member);
    let subject = model.map(|model| DocumentSubject::Model(model.id.clone()));
    match subject {
        Some(subject) => {
            action(state, format!("Open {label}"), Command::Shell(ShellCmd::OpenDocument(subject)))
        }
        None => action(state, format!("Open {label}"), Command::Shell(ShellCmd::SetPage(Page::Home)))
            .refused_for(Some("The Models library has no model of this name.")),
    }
    .with_icon(IconId::ArrowUpRight)
}
