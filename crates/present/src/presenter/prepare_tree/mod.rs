//! The setup tree (P16): the project, its Setups, each with its models (the machine, its fixtures
//! and the part, as the setup's assembly places them, each with its Coordinates and the models
//! it is made of) and its stock, its operations with their toolpaths, groups and paths, and its
//! Coordinates; the search, and the selection bar. Every row is a tree node, as every tree has
//! them.

use openspindle_app::{AppState, Command, Dialog, ImportCmd, PrepareCmd, SelectMode, ShellCmd, ViewCmd};
use std::collections::HashSet;
use std::sync::Arc;

use openspindle_ports::{
    DiagnosticLevel, DiagnosticSubject, Edit, ItemRef, OperationId, SetupFolder, SetupId, SetupOutline,
    ToolpathData, ToolpathDiagnostic,
};

use super::model_tree::hits;
use super::{action, count};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, BadgeVm, EyeVm, LoadingVm, MenuEntryVm, RowId, SelectVm, SetupTreeVm, Severity, TextFieldVm,
    TextTarget, Tone, TreeActionVm, TreeGroupVm, TreeItemVm, TreeNodeVm, TreeVm,
};

mod models;
mod operations;
mod selection_bar;
use crate::vm::Availability;
pub(in crate::presenter) use models::*;
use operations::*;
use selection_bar::*;

/// An operation a setup may hold at most (Duplicate's limit).
const OPERATIONS_LIMIT: usize = 100;

/// Why Duplicate is refused at the limit (the workspace's own refusal).
const OPERATIONS_FULL: &str = "A setup holds at most 100 operations.";

/// What a setup's Operations say while its toolpaths are worked out.
const COMPUTING: &str = "Computing toolpaths…";

/// The tree's view model, made again only when what it shows changed: the outline (with the tool
/// library the tool pictures are drawn from), a setup's plan, whether it is being computed or its
/// reference diagnostics, the selection, the search, what is hidden, or whether edits and
/// imports are allowed. Each setup's Coordinates, which are live, are added to it every frame
/// (`with_coordinates`).
#[derive(Default)]
pub(super) struct TreeMemo {
    key: Option<TreeKey>,
    vm: Option<Arc<SetupTreeVm>>,
}

/// What the tree is made of; the `Arc`s are held so their addresses identify them.
struct TreeKey {
    outline: Arc<openspindle_ports::Outline>,
    toolpaths: Vec<Option<Arc<ToolpathData>>>,
    /// Whether each setup's toolpath is being computed.
    computing: Vec<bool>,
    /// Each setup's reference diagnostics, which its error counts include.
    references: Vec<Option<Arc<[ToolpathDiagnostic]>>>,
    selection: Vec<ItemRef>,
    search: String,
    hidden: HashSet<ItemRef>,
    visibility: openspindle_ports::ViewVisibility,
    availability: [Availability; 5],
    /// The Models library's models, which the machine and other models open the document of.
    models: Vec<String>,
}

impl TreeKey {
    fn same(&self, state: &AppState) -> bool {
        let outline = &state.workspace.outline;
        Arc::ptr_eq(&self.outline, outline)
            && self.toolpaths.len() == outline.setups.len()
            && self.toolpaths.iter().zip(&outline.setups).all(|(memo, plate)| {
                match (memo, toolpath(state, &plate.id)) {
                    (Some(memo), Some(now)) => Arc::ptr_eq(memo, now),
                    (None, None) => true,
                    _ => false,
                }
            })
            && self.computing == computing(state)
            && self.references.len() == outline.setups.len()
            && self.references.iter().zip(&outline.setups).all(|(memo, plate)| {
                match (memo, references(state, &plate.id)) {
                    (Some(memo), Some(now)) => Arc::ptr_eq(memo, now),
                    (None, None) => true,
                    _ => false,
                }
            })
            && self.selection == state.prepare.selection
            && self.search == state.prepare.search
            && self.hidden == state.view.hidden
            && self.visibility == state.view.visibility
            && self.availability == availabilities(state)
            && self.models == listed_models(state)
    }

    fn of(state: &AppState) -> Self {
        let outline = &state.workspace.outline;
        Self {
            outline: Arc::clone(outline),
            toolpaths: outline.setups.iter().map(|plate| toolpath(state, &plate.id).cloned()).collect(),
            computing: computing(state),
            references: outline.setups.iter().map(|plate| references(state, &plate.id).cloned()).collect(),
            selection: state.prepare.selection.clone(),
            search: state.prepare.search.clone(),
            hidden: state.view.hidden.clone(),
            visibility: state.view.visibility,
            availability: availabilities(state),
            models: listed_models(state),
        }
    }
}

/// The ids of the Models library's models, as listed.
fn listed_models(state: &AppState) -> Vec<String> {
    state.model_library.list.iter().flatten().map(|model| model.id.clone()).collect()
}

/// Whether each setup's toolpath is being computed, in the setups' order.
fn computing(state: &AppState) -> Vec<bool> {
    let plates = &state.workspace.outline.setups;
    plates.iter().map(|plate| is_computing(state, &plate.id)).collect()
}

fn is_computing(state: &AppState, plate: &SetupId) -> bool {
    state.toolpaths.get(plate).is_some_and(|slot| slot.slot.is_pending())
}

/// Whether the tree's kinds of command are allowed now: an edit, Import…, Update from Fusion, a
/// dialog, and what every operation's Start interactive shares.
fn availabilities(state: &AppState) -> [Availability; 5] {
    let plate = SetupId::default();
    let operation = OperationId::default();
    [
        openspindle_app::availability(state, &Command::Edit(Edit::SelectSetup(None))).into(),
        openspindle_app::availability(state, &Command::Import(ImportCmd::Files(None))).into(),
        openspindle_app::availability(
            state,
            &Command::Import(ImportCmd::FusionUpdate { setup: plate.clone(), operation }),
        )
        .into(),
        openspindle_app::availability(
            state,
            &Command::Shell(ShellCmd::OpenDialog(Dialog::Models(Some(plate)))),
        )
        .into(),
        // What every operation's Start interactive shares (a job running, a flow's run going, the
        // machine ready); each row's own comes from the outline.
        openspindle_app::flow_start_ready(state).into(),
    ]
}

impl TreeMemo {
    /// The tree for `state`: the same `Arc` while nothing it shows changed.
    pub(super) fn get(&mut self, state: &AppState) -> Arc<SetupTreeVm> {
        if let (Some(key), Some(vm)) = (&self.key, &self.vm)
            && key.same(state)
        {
            return Arc::clone(vm);
        }
        let vm = Arc::new(vm(state));
        self.key = Some(TreeKey::of(state));
        self.vm = Some(Arc::clone(&vm));
        vm
    }
}

/// `tree` with each setup's `coordinates` (by its setup) last under it: a setup shows while its
/// Coordinates match the search, and a coordinate selected is revealed. The rows of `tree` are
/// shared, not copied.
pub(super) fn with_coordinates(tree: &SetupTreeVm, coordinates: Vec<(SetupId, TreeNodeVm)>) -> SetupTreeVm {
    let mut vm = tree.clone();
    let searching = vm.tree.searching();
    let mut found = None;
    if let Some(TreeNodeVm::Item(project)) = vm.tree.nodes.first_mut() {
        let project = Arc::make_mut(project);
        if let Some(TreeNodeVm::Group(setups)) = project.children.first_mut() {
            let setups = Arc::make_mut(setups);
            for (plate, coordinates) in coordinates {
                let row = RowId::setup(&plate);
                let held = setups.children.iter_mut().find(|setup| *setup.row() == row);
                if let Some(TreeNodeVm::Item(setup)) = held {
                    let setup = Arc::make_mut(setup);
                    setup.shown = setup.shown || coordinates.shown();
                    found = found.or_else(|| {
                        coordinates.reveal().map(|mut reveal| {
                            reveal
                                .ancestors
                                .splice(0..0, [project.row.clone(), setups.row.clone(), setup.row.clone()]);
                            reveal
                        })
                    });
                    setup.children.push(coordinates);
                }
            }
            setups.shown = !searching || setups.children.iter().any(TreeNodeVm::shown);
            project.shown = setups.shown;
        }
    }
    vm.tree.reveal = vm.tree.reveal.or(found);
    vm.tree.empty = match searching && !vm.tree.nodes.iter().any(TreeNodeVm::shown) {
        true => tree.tree.empty.clone().or_else(|| Some(no_matches())),
        false => None,
    };
    vm
}

/// What the tree says while its search shows no row.
fn no_matches() -> crate::vm::EmptyVm {
    crate::vm::EmptyVm::new("No matches").with_look(crate::vm::EmptyLook::Inline)
}

fn vm(state: &AppState) -> SetupTreeVm {
    let outline = &state.workspace.outline;
    let query = state.prepare.search.trim().to_lowercase();
    let count = outline.setups.len();
    let plates: Vec<TreeNodeVm> = outline
        .setups
        .iter()
        .enumerate()
        .map(|(index, plate)| TreeNodeVm::item(setup_node(state, &query, index, plate)))
        .collect();
    let add = add_setup(state).with_icon(IconId::Plus);
    let mut setups = TreeGroupVm::new(RowId::setups(), IconId::Layers3, "Setups");
    setups.count = Some(BadgeVm::count(count, "setup", "setups"));
    setups.menu = vec![MenuEntryVm::action(menu_item(&add, "Add Setup"))];
    setups.actions = vec![TreeActionVm::Action(add)];
    setups.shown = query.is_empty() || plates.iter().any(TreeNodeVm::shown);
    setups.children = plates;
    let mut project =
        TreeItemVm::new(RowId::project(), IconId::FolderOpen, super::shell::project_name(state));
    project.shown = setups.shown;
    project.children = vec![TreeNodeVm::group(setups)];
    let search = TextFieldVm::search("Search", state.prepare.search.clone(), TextTarget::TreeSearch)
        .with_placeholder("Search");
    SetupTreeVm {
        tree: TreeVm::new(search, vec![TreeNodeVm::item(project)]),
        add_program: (count == 0).then(|| {
            action(state, "Add Program", Command::Import(ImportCmd::Files(None))).with_icon(IconId::Plus)
        }),
        selection_bar: selection_bar(state),
    }
}

/// Add setup: an empty setup after the others, selected. The empty setup a new project starts
/// with stays beside it, as a setup of the user's own.
fn add_setup(state: &AppState) -> ActionVm {
    let outline = &state.workspace.outline;
    let Some(plate) = outline.new_setup.clone() else {
        let mut add =
            action(state, "Add Setup", Command::Edit(Edit::SetupsAdd { setups: Vec::new(), select: true }));
        add.availability = Availability::unavailable("Setups cannot be added to this project.");
        return add;
    };
    let mut edits: Vec<Edit> = outline
        .setups
        .iter()
        .filter(|plate| plate.example)
        .map(|plate| Edit::SetupKeep { setup: plate.id.clone() })
        .collect();
    edits.push(Edit::SetupsAdd { setups: vec![plate], select: true });
    action(state, "Add Setup", Command::Edit(Edit::Batch { edits }))
}

/// Refused for `reason` unless `allowed`, for where it is (the first setup's Move up).
fn refused_unless(action: ActionVm, allowed: bool, reason: &str) -> ActionVm {
    match allowed {
        true => action,
        false => action.refused_for(Some(reason)),
    }
}

fn select_setup(plate: &SetupId) -> Command {
    Command::Edit(Edit::SelectSetup(Some(plate.clone())))
}

/// Selects `items` of `setup` alone (their setup too).
fn select_items(plate: &SetupId, items: Vec<ItemRef>) -> SelectVm {
    SelectVm::new(selecting(plate, items))
}

/// What selecting `items` of `setup` alone sends: the setup, then them.
fn selecting(plate: &SetupId, items: Vec<ItemRef>) -> Vec<Command> {
    vec![select_setup(plate), Command::Prepare(PrepareCmd::Select { items, mode: SelectMode::Replace })]
}

/// Selects the setup alone.
fn select_only_setup(plate: &SetupId) -> SelectVm {
    SelectVm::new(vec![select_setup(plate), Command::Prepare(PrepareCmd::ClearSelection)])
}

/// What a click on the child `at` of an operation selects, among `peers` (its toolpaths, or its
/// paths, in the tree's order, each with whether it is selected): it alone with its operation; a
/// ⌘-click adds it or takes it away; a Shift-click its peers from the one selected first.
fn peer_select(
    plate: &SetupId,
    operation: &ItemRef,
    operation_selected: bool,
    peers: &[(ItemRef, bool)],
    at: usize,
) -> SelectVm {
    let with_operation = |children: &[(ItemRef, bool)]| {
        let mut items = vec![operation.clone()];
        items.extend(children.iter().map(|(item, _)| item.clone()));
        selecting(plate, items)
    };
    let alone = with_operation(peers.get(at..=at).unwrap_or_default());
    let toggle = match (operation_selected, peers.get(at)) {
        (true, Some((item, _))) => {
            vec![Command::Prepare(PrepareCmd::Select { items: vec![item.clone()], mode: SelectMode::Toggle })]
        }
        _ => alone.clone(),
    };
    let anchor = peers.iter().position(|(_, selected)| *selected).filter(|_| operation_selected);
    let range = match anchor {
        Some(anchor) => with_operation(peers.get(anchor.min(at)..=anchor.max(at)).unwrap_or_default()),
        None => alone.clone(),
    };
    SelectVm { commands: alone, toggle: Some(toggle), range: Some(range) }
}

/// An eye over `items`, named `name` ("fixtures of Setup 1"): all of them hidden shows them, else
/// hides them all.
fn eye(state: &AppState, items: Vec<ItemRef>, name: &str) -> EyeVm {
    let hidden = items.iter().filter(|item| state.view.is_hidden(item)).count();
    let shown = items.is_empty() || hidden < items.len();
    let verb = match shown {
        true => "Hide",
        false => "Show",
    };
    let commands =
        items.into_iter().map(|item| Command::View(ViewCmd::SetHidden { item, hidden: shown })).collect();
    let label = format!("{verb} {name} in the 3D view");
    eye_of(state, shown, label, verb, commands, name)
}

/// An eye `shown` or not, said `label` and in a menu `item`, emitting `commands`; refused while
/// there are no `name` (its command, the view's visibility as it is, is then never sent).
fn eye_of(
    state: &AppState,
    shown: bool,
    label: String,
    item: &str,
    commands: Vec<Command>,
    name: &str,
) -> EyeVm {
    let mut commands = commands.into_iter();
    let mut action = match commands.next() {
        Some(first) => ActionVm::new(label, first, Availability::allowed()),
        None => ActionVm::new(
            label,
            Command::View(ViewCmd::Visibility(state.view.visibility)),
            Availability::unavailable(format!("There are no {name}.")),
        ),
    };
    action.then = commands.collect();
    let action = action.with_icon(eye_icon(shown));
    EyeVm { item: menu_item(&action, item), action }
}

/// An eye's icon: open while what it covers shows.
fn eye_icon(shown: bool) -> IconId {
    match shown {
        true => IconId::Eye,
        false => IconId::EyeOff,
    }
}

/// `action` as a menu item says it.
fn menu_item(action: &ActionVm, label: impl Into<String>) -> ActionVm {
    ActionVm { label: label.into(), icon: None, ..action.clone() }
}

/// `action` as its row's menu entry, said by the verb `label`.
fn entry(action: &ActionVm, label: impl Into<String>) -> MenuEntryVm {
    MenuEntryVm::action(menu_item(action, label))
}

/// A setup's Update from Autodesk Fusion for its operations' `updates`: the one's own, or one that
/// sends each of them that can run now; None without any.
fn update_programs(updates: &[&ActionVm]) -> Option<ActionVm> {
    let [first, rest @ ..] = updates else {
        return None;
    };
    if rest.is_empty() {
        return Some((*first).clone());
    }
    let label = "Update from Autodesk Fusion".to_owned();
    let ready: Vec<&ActionVm> = updates.iter().copied().filter(|update| update.enabled()).collect();
    let (lead, more) = ready.split_first().map_or((*first, &[][..]), |(lead, more)| (*lead, more));
    let mut action = ActionVm::new(label, lead.command.clone(), lead.availability.clone());
    action.then = more.iter().map(|update| update.command.clone()).collect();
    Some(action.with_icon(IconId::RefreshCw))
}

/// A group row's menu item over `items`, named `name`: "Hide All" while any shows, else "Show
/// all".
fn show_all(state: &AppState, items: Vec<ItemRef>, name: &str) -> EyeVm {
    let all_hidden = !items.is_empty() && items.iter().all(|item| state.view.is_hidden(item));
    let label = match all_hidden {
        true => "Show All",
        false => "Hide All",
    };
    let commands = items
        .into_iter()
        .map(|item| Command::View(ViewCmd::SetHidden { item, hidden: !all_hidden }))
        .collect();
    eye_of(state, !all_hidden, label.to_owned(), label, commands, name)
}

/// The errors of the setup's program that keep it from running, of `operation` alone when
/// given.
fn errors(state: &AppState, plate: &SetupId, operation: Option<&OperationId>) -> Option<BadgeVm> {
    let count = state
        .toolpaths
        .get(plate)?
        .diagnostics()
        .filter(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .filter(|diagnostic| match (operation, &diagnostic.subject) {
            (None, _) => true,
            (Some(id), DiagnosticSubject::Operation { operation }) => operation == id,
            (Some(_), _) => false,
        })
        .count();
    (count > 0).then(|| {
        BadgeVm::new(count.to_string(), Severity::Error.tone())
            .with_tooltip(crate::format::count(count, "Problem", "Problems"))
    })
}

/// The search's rule for a row: it shows when `all` (a row over it matches by its own words) or
/// when it or something under it matches. Without a search every row matches.
fn shown(all: bool, matched: bool) -> bool {
    all || matched
}

fn setup_node(state: &AppState, query: &str, index: usize, plate: &SetupOutline) -> TreeItemVm {
    let outline = &state.workspace.outline;
    let owner = &plate.label;
    let id = &plate.id;
    let selection = &state.prepare.selection;
    let plate_selected = outline.selected.as_ref() == Some(id);
    // A named setup is still found by its number.
    let search = format!("Setup {} {}", index + 1, plate.name);
    let plate_hit = hits(query, &search);

    let mut children = vec![models_group(state, query, plate, plate_selected, plate_hit)];

    let operations_search = format!("{search} Operations");
    let operations_hit = hits(query, &operations_search);
    let operation_items: Vec<ItemRef> = plate
        .operations
        .iter()
        .map(|operation| ItemRef::Operation { setup: id.clone(), operation: operation.id.clone() })
        .collect();
    let mut updates: Vec<ActionVm> = Vec::new();
    let operation_nodes: Vec<TreeNodeVm> = plate
        .operations
        .iter()
        .enumerate()
        .map(|(position, operation)| {
            let all = plate_hit || operations_hit;
            let (node, update) = operation_node(
                state,
                query,
                &operations_search,
                plate,
                position,
                operation,
                plate_selected,
                all,
            );
            updates.extend(update);
            TreeNodeVm::item(node)
        })
        .collect();
    let operations_count = count(operation_nodes.len(), "operation", "operations");
    let open_add = Command::Shell(ShellCmd::OpenDialog(Dialog::AddOperation(id.clone())));
    let add_operation = ActionVm::new(
        format!("Add Operation to {owner}"),
        select_setup(id),
        openspindle_app::availability(state, &open_add).into(),
    )
    .then(open_add)
    .with_icon(IconId::Plus);
    // Its operations from Fusion, updated from there in one click.
    let update_programs = update_programs(&updates.iter().collect::<Vec<_>>());
    let operations_name = format!("operations of {owner}");
    let mut operations = TreeGroupVm::new(RowId::operations(id), IconId::ListOrdered, "Operations");
    operations.title = format!("Operations of {owner}");
    operations.count =
        Some(BadgeVm::new(operation_nodes.len().to_string(), Tone::Secondary).with_tooltip(operations_count));
    operations.eye = Some(eye(state, operation_items.clone(), &operations_name));
    operations.loading = is_computing(state, id).then(|| LoadingVm::new(COMPUTING));
    operations.menu = vec![
        entry(&add_operation, "Add Operation…"),
        MenuEntryVm::Separator,
        MenuEntryVm::action(show_all(state, operation_items, &operations_name).item),
    ];
    operations.actions = vec![TreeActionVm::Action(add_operation)];
    operations.selected = plate_selected && selection.contains(&folder_item(id, SetupFolder::Operations));
    operations.select = Some(select_items(id, vec![folder_item(id, SetupFolder::Operations)]));
    operations.shown = shown(plate_hit, operations_hit || operation_nodes.iter().any(TreeNodeVm::shown));
    operations.children = operation_nodes;
    children.push(TreeNodeVm::group(operations));

    let neighbour = |offset: isize| {
        index.checked_add_signed(offset).and_then(|at| outline.setups.get(at)).map(|plate| plate.id.clone())
    };
    let move_to = |label: String, target: Option<SetupId>, icon: IconId, end: &str| {
        let command = Command::Edit(Edit::SetupMove {
            setup: id.clone(),
            target: target.clone().unwrap_or_else(|| id.clone()),
        });
        refused_unless(action(state, label, command), target.is_some(), end).with_icon(icon)
    };
    let anything_selected = selection.iter().any(|item| {
        item.setup() == id
            && matches!(
                item,
                ItemRef::Operation { .. }
                    | ItemRef::Coordinate { .. }
                    | ItemRef::Folder { .. }
                    | ItemRef::Node { .. }
                    | ItemRef::Point { .. }
            )
    });
    let mut item = TreeItemVm::new(RowId::setup(id), IconId::Layers3, owner.clone());
    item.badge = errors(state, id, None);
    let move_up =
        move_to(format!("Move {owner} Up"), neighbour(-1), IconId::ArrowUp, "It is the first setup.");
    let move_down =
        move_to(format!("Move {owner} Down"), neighbour(1), IconId::ArrowDown, "It is the last setup.");
    let remove =
        action(state, format!("Remove {owner}"), Command::Edit(Edit::SetupRemove { setup: id.clone() }))
            .with_icon(IconId::X);
    item.menu = update_programs
        .iter()
        .map(|update| entry(update, "Update from Autodesk Fusion"))
        .chain([entry(&move_up, "Move Up"), entry(&move_down, "Move Down"), entry(&remove, "Remove")])
        .collect();
    item.actions =
        update_programs.into_iter().chain([move_up, move_down, remove]).map(TreeActionVm::Action).collect();
    item.selected = plate_selected && !anything_selected;
    item.select = Some(select_only_setup(id));
    item.shown = plate_hit || children.iter().any(TreeNodeVm::shown);
    item.children = children;
    item
}

/// A folder of the setup as the selection names it.
fn folder_item(plate: &SetupId, folder: SetupFolder) -> ItemRef {
    ItemRef::Folder { setup: plate.clone(), folder }
}
