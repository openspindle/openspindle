//! A setup's Operations in the tree: each operation's row with its tool, its toolpaths, their
//! groups and its paths, and the actions on each.

use super::super::model_tree::hits;
use super::super::{action, tool_library};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, BadgeVm, GroupTarget, MenuEntryVm, RowId, TextFieldVm, TextTarget, TreeActionVm, TreeItemVm,
    TreeNodeVm, TreeToolVm, TreeValueVm,
};
use openspindle_app::{
    AppState, Command, Dialog, FlowCmd, ImportCmd, PcbCmd, PrepareCmd, SelectMode, ShellCmd,
};
use openspindle_ports::{
    Edit, FlowSubject, Group, ItemRef, OperationId, OperationKind, OperationOutline, SectionKind,
    SectionSpan, SetupId, SetupOutline, Tool, ToolpathData, ToolpathDiagnostic,
};
use std::collections::HashSet;
use std::sync::Arc;

use super::*;

/// The setup's toolpath once it is computed, else the one before it while it is: an operation's
/// toolpath rows keep their shape while its toolpath is computed again.
pub(super) fn toolpath<'a>(state: &'a AppState, plate: &SetupId) -> Option<&'a Arc<ToolpathData>> {
    state.toolpaths.get(plate)?.latest()
}

/// The setup's reference diagnostics, while it has a plan key.
pub(super) fn references<'a>(state: &'a AppState, plate: &SetupId) -> Option<&'a Arc<[ToolpathDiagnostic]>> {
    state.toolpaths.get(plate).map(|slot| &slot.references)
}

/// The sections the tree lists: the toolpaths and a probe's traced paths, not a program's setup,
/// tool changes, probing, pauses, messages or end, which the G-code listing still shows. A
/// probing operation's moves between its touches are no toolpath: it lists only its traces.
pub(super) fn shown_sections<'a>(plate: &SetupOutline, data: &'a ToolpathData) -> Vec<&'a SectionSpan> {
    data.sections
        .iter()
        .filter(|section| match section.kind {
            SectionKind::Scan => true,
            SectionKind::Toolpath => !probing(plate, data, section.operation),
            _ => false,
        })
        .collect()
}

/// Whether the plan's operation `index` is a probing operation.
pub(super) fn probing(plate: &SetupOutline, data: &ToolpathData, index: u16) -> bool {
    data.operations.get(usize::from(index)).is_some_and(|span| {
        plate
            .operations
            .iter()
            .any(|operation| operation.id == span.id && operation.kind == OperationKind::Probing)
    })
}

/// The setup's groups as the tree shows them: a group keeps the shown sections that still exist,
/// a section belongs to the first group that lists it, and a group left without sections is
/// not shown.
pub(super) fn live_groups(groups: &[Group], sections: &[&SectionSpan]) -> Vec<Group> {
    let existing: HashSet<&str> = sections.iter().map(|section| section.id.as_str()).collect();
    let mut claimed: HashSet<&str> = HashSet::new();
    groups
        .iter()
        .filter_map(|group| {
            let section_ids: Vec<String> = group
                .section_ids
                .iter()
                .filter(|id| existing.contains(id.as_str()) && claimed.insert(id.as_str()))
                .cloned()
                .collect();
            (!section_ids.is_empty()).then(|| Group { section_ids, ..group.clone() })
        })
        .collect()
}

/// The index into the plan's operations of `operation`.
pub(super) fn span_index(data: &ToolpathData, operation: &OperationId) -> Option<usize> {
    data.operations.iter().position(|span| &span.id == operation)
}

/// A section kind's icon.
pub(super) fn section_icon(kind: SectionKind) -> IconId {
    match kind {
        SectionKind::ToolChange => IconId::Wrench,
        SectionKind::Probe => IconId::LandPlot,
        SectionKind::SingleSurface => IconId::ArrowDownToLine,
        SectionKind::Scan => IconId::SquareDashed,
        SectionKind::Pause => IconId::Pause,
        SectionKind::Toolpath
        | SectionKind::Setup
        | SectionKind::End
        | SectionKind::Metadata
        | SectionKind::Message => IconId::ListTree,
    }
}

/// Millimetres without the zeros three decimals leave ("6", "3.175").
pub(super) fn compact_millimeters(value: f64) -> String {
    let text = crate::vm::three_decimals(value);
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text,
    }
}

/// "T3 Ø3.175 mm Flat End Mill", "T0 Touch Probe", "T2 Missing from the library".
pub(super) fn tool_text(number: Option<i64>, tool: Option<&Tool>, assigned: bool) -> String {
    let mut words: Vec<String> = number.map(|number| format!("T{number}")).into_iter().collect();
    match tool {
        Some(tool) if tool.kind == openspindle_ports::ToolKind::Probe => words.push("Touch Probe".to_owned()),
        Some(tool) => {
            if let Some(diameter) = tool.diameter.filter(|diameter| diameter.is_finite() && *diameter > 0.0) {
                words.push(format!("Ø{} mm", compact_millimeters(diameter)));
            }
            let kind = crate::vm::kind_label(tool.kind.name());
            match kind.is_empty() {
                true => words.push(tool.name.clone()),
                false => words.push(kind),
            }
        }
        None if assigned => words.push("Missing from the library".to_owned()),
        None => words.push("Select Tool".to_owned()),
    }
    words.join(" ")
}

/// The library tool the setup's T `number` holds, and its words.
pub(super) fn setup_tool<'a>(
    state: &'a AppState,
    plate: &SetupOutline,
    number: Option<i64>,
) -> (Option<&'a Tool>, String) {
    let id = plate.tools.iter().find(|entry| entry.number == number).and_then(|entry| entry.tool.as_ref());
    let tool = id.and_then(|id| state.workspace.outline.tools.iter().find(|tool| &tool.id == id));
    (tool, tool_text(number, tool, id.is_some()))
}

/// The operation's first tool, "+1" for the others; None while it uses none.
pub(super) fn tool_node(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
) -> Option<TreeToolVm> {
    // Two of its own numbers may run as one of the setup's.
    let mut numbers: Vec<Option<i64>> = Vec::new();
    for binding in &operation.tools {
        if !numbers.contains(&binding.setup) {
            numbers.push(binding.setup);
        }
    }
    let tools: Vec<(Option<&Tool>, String)> =
        numbers.into_iter().map(|number| setup_tool(state, plate, number)).collect();
    let (first, text) = tools.first()?;
    Some(TreeToolVm {
        picture: first.and_then(tool_library::picture),
        text: text.clone(),
        more: (tools.len() > 1).then(|| format!("+{}", tools.len() - 1)),
    })
}

/// A copy's id: the operation's own with "-copy", numbered past those the setup has.
pub(super) fn copy_id(plate: &SetupOutline, operation: &OperationOutline) -> OperationId {
    let taken = |candidate: &str| plate.operations.iter().any(|item| item.id.as_str() == candidate);
    let base = format!("{}-copy", operation.id);
    let mut candidate = base.clone();
    let mut n = 2;
    while taken(&candidate) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    OperationId::new(candidate)
}

/// What an operation's rows are made from: its setup, it, what selects it, and whether it is
/// selected.
pub(super) struct OperationRow<'a> {
    plate: &'a SetupOutline,
    operation: &'a OperationOutline,
    item: ItemRef,
    selected: bool,
}

/// An operation's row, its actions and menu and what it holds (its toolpaths, their groups and
/// its paths), and its Update from Autodesk Fusion for its setup's; `all` while a row over it
/// matches by its own words.
#[allow(clippy::too_many_arguments)]
pub(super) fn operation_node(
    state: &AppState,
    query: &str,
    parent: &str,
    plate: &SetupOutline,
    position: usize,
    operation: &OperationOutline,
    plate_selected: bool,
    all: bool,
) -> (TreeItemVm, Option<ActionVm>) {
    let outline = &state.workspace.outline;
    let id = &plate.id;
    let op = &operation.id;
    let label = operation.label().to_owned();
    let item = ItemRef::Operation { setup: id.clone(), operation: op.clone() };
    let selected = plate_selected && state.prepare.selection.contains(&item);
    let search = format!("{parent} {label}");
    let edit = |edit: Edit| Command::Edit(edit);
    let count = plate.operations.len();
    let suppress_label = match operation.suppressed {
        true => "Unsuppress",
        false => "Suppress",
    };
    let copy = copy_id(plate, operation);
    // What it holds shows whole when it matches by its own words.
    let matched = hits(query, &search);
    let all_below = all || matched;
    let row = OperationRow { plate, operation, item: item.clone(), selected };
    let mut children = toolpath(state, id)
        .map(|data| section_children(state, query, &search, &row, data, all_below))
        .unwrap_or_default();
    // A machining operation lists its toolpaths only when it has several; a probing operation
    // keeps its traces.
    let toolpaths: usize = children.iter().map(|child| child.children().len().max(1)).sum();
    if operation.kind != OperationKind::Probing && toolpaths < 2 {
        children.clear();
    }
    children.extend(
        toolpath(state, id)
            .and_then(|data| paths_node(state, query, &search, &row, data, all_below))
            .map(TreeNodeVm::item),
    );
    let own = |verb: &str, rest: &str| format!("{verb} {label}{rest}");
    let move_to_index = |label: String, to: Option<usize>, icon: IconId, end: &str| {
        let index = to.and_then(|to| u32::try_from(to).ok()).unwrap_or(0);
        let command = edit(Edit::OperationMove { setup: id.clone(), operation: op.clone(), index });
        refused_unless(action(state, label, command), to.is_some(), end).with_icon(icon)
    };
    let targets: Vec<ActionVm> = outline
        .setups
        .iter()
        .map(|target| {
            let mut moved = action(
                state,
                target.label.clone(),
                edit(Edit::OperationMoveToSetup {
                    setup: id.clone(),
                    operation: op.clone(),
                    to_plate: target.id.clone(),
                }),
            );
            // The inspector shows the selected setup's operations: a selected one is followed.
            if selected {
                moved = moved.then(select_setup(&target.id)).then(Command::Prepare(PrepareCmd::Select {
                    items: vec![ItemRef::Operation { setup: target.id.clone(), operation: op.clone() }],
                    mode: SelectMode::Replace,
                }));
            }
            refused_unless(moved, target.id != *id, "It is on this setup.")
        })
        .collect();
    let move_up = move_to_index(
        own("Move", " Up"),
        position.checked_sub(1),
        IconId::ArrowUp,
        "It is the first operation.",
    );
    let move_down = move_to_index(
        own("Move", " Down"),
        (position + 1 < count).then_some(position + 1),
        IconId::ArrowDown,
        "It is the last operation.",
    );
    let view_source = action(
        state,
        own("View Source of", ""),
        Command::Shell(ShellCmd::OpenDialog(Dialog::NcSource { setup: id.clone(), operation: op.clone() })),
    )
    .with_icon(IconId::FileCode2);
    let remove = action(
        state,
        own("Remove", ""),
        edit(Edit::OperationRemove { setup: id.clone(), operation: op.clone() }),
    )
    .with_icon(IconId::X);
    let update_from_fusion = operation.fusion.as_ref().map(|_| {
        action(
            state,
            "Update from Autodesk Fusion",
            Command::Import(ImportCmd::FusionUpdate { setup: id.clone(), operation: op.clone() }),
        )
        .with_icon(IconId::RefreshCw)
    });
    // A PCB operation's file is replaced, or updated once it changed on disk: its row has both
    // either way.
    let files = super::super::pcb::file_actions(state, id, operation, &label).map(|(replace, update)| {
        let update = update.unwrap_or_else(|| {
            let command = Command::Pcb(PcbCmd::UpdateLinked { setup: id.clone(), operation: op.clone() });
            action(state, own("Update", " from File"), command)
                .with_icon(IconId::RefreshCw)
                .refused_for(Some("The file has not changed."))
        });
        (replace, update)
    });
    let duplicate = action(
        state,
        own("Duplicate", ""),
        edit(Edit::OperationDuplicate { setup: id.clone(), operation: op.clone(), copy: copy.clone() }),
    )
    .then(select_setup(id))
    .then(Command::Prepare(PrepareCmd::Select {
        items: vec![ItemRef::Operation { setup: id.clone(), operation: copy }],
        mode: SelectMode::Replace,
    }));
    let suppress = action(
        state,
        own(suppress_label, ""),
        edit(Edit::SuppressOperation {
            setup: id.clone(),
            operation: op.clone(),
            suppressed: !operation.suppressed,
        }),
    );
    // The menu is its row's: its entries say what they do, the row says to what; the actions keep
    // their names for undo, tooltips and approvals.
    let mut menu = Vec::new();
    if operation.kind == OperationKind::Probing {
        let start = Command::Flow(FlowCmd::Start(FlowSubject::Operation {
            setup: id.clone(),
            operation: op.clone(),
        }));
        menu.extend([MenuEntryVm::action(action(state, "Start Interactive", start)), MenuEntryVm::Separator]);
    }
    menu.push(entry(&suppress, suppress_label));
    if let Some(update) = &update_from_fusion {
        menu.extend([entry(update, "Update from Autodesk Fusion"), MenuEntryVm::Separator]);
    }
    if let Some((replace, update)) = &files {
        menu.extend([
            entry(replace, "Replace File"),
            entry(update, "Update from File"),
            MenuEntryVm::Separator,
        ]);
    }
    menu.extend([
        entry(&view_source, "View Source"),
        entry(&move_up, "Move Up"),
        entry(&move_down, "Move Down"),
        MenuEntryVm::Separator,
        entry(&refused_unless(duplicate, count < OPERATIONS_LIMIT, OPERATIONS_FULL), "Duplicate"),
        MenuEntryVm::Submenu {
            label: "Move to".to_owned(),
            icon: None,
            availability: move_to_availability(&outline.setups, id, &targets),
            entries: targets.into_iter().map(MenuEntryVm::action).collect(),
        },
        MenuEntryVm::Separator,
        entry(&remove, "Remove"),
    ]);
    let mut actions: Vec<TreeActionVm> = Vec::new();
    actions.extend(update_from_fusion.clone().map(TreeActionVm::Action));
    if let Some((replace, update)) = files {
        actions.extend([TreeActionVm::Action(update), TreeActionVm::Action(replace)]);
    }
    actions.extend([move_up, move_down, view_source, remove].map(TreeActionVm::Action));
    let mut node = TreeItemVm::new(RowId::operation(id, op), IconId::FileCode2, label.clone());
    node.title = operation.name.clone();
    node.value = tool_node(state, plate, operation).map(TreeValueVm::Tool);
    node.eye = Some(eye(state, vec![item.clone()], &label));
    node.badge = errors(state, id, Some(op));
    node.actions = actions;
    node.menu = menu;
    node.rename = Some(TextFieldVm::operation_name(id.clone(), op.clone(), operation.name.clone()));
    node.muted = operation.suppressed;
    node.open = false;
    node.selected = selected;
    node.select = Some(select_items(id, vec![item]));
    node.shown = shown(all, matched || children.iter().any(TreeNodeVm::shown));
    node.children = children;
    (node, update_from_fusion)
}

/// An operation's child among its toolpaths: a group of them, or one.
pub(super) enum Child<'a> {
    Group(Group, Vec<&'a SectionSpan>),
    Section(&'a SectionSpan),
}

/// An operation's toolpaths, with the groups that start among them; `all` while a row over them
/// matches by its own words.
pub(super) fn section_children(
    state: &AppState,
    query: &str,
    parent: &str,
    row: &OperationRow<'_>,
    data: &ToolpathData,
    all: bool,
) -> Vec<TreeNodeVm> {
    let plate = row.plate;
    let Some(index) = span_index(data, &row.operation.id) else {
        return Vec::new();
    };
    let index = u16::try_from(index).unwrap_or(u16::MAX);
    let shown_spans = shown_sections(plate, data);
    let groups = live_groups(&plate.groups, &shown_spans);
    let grouped: HashSet<&str> =
        groups.iter().flat_map(|group| group.section_ids.iter().map(String::as_str)).collect();
    let layout: Vec<Child<'_>> = shown_spans
        .iter()
        .filter(|section| section.operation == index)
        .filter_map(|section| {
            match groups.iter().find(|group| group.section_ids.first() == Some(&section.id)) {
                Some(group) => {
                    let members = group
                        .section_ids
                        .iter()
                        .filter_map(|member| {
                            shown_spans.iter().copied().find(|section| &section.id == member)
                        })
                        .collect();
                    Some(Child::Group(group.clone(), members))
                }
                None => (!grouped.contains(section.id.as_str())).then_some(Child::Section(section)),
            }
        })
        .collect();
    // The toolpaths in the tree's order, which a Shift-click selects a run of.
    let section_ref = |section: &SectionSpan| ItemRef::Section {
        setup: plate.id.clone(),
        operation: row.operation.id.clone(),
        section: section.id.clone(),
    };
    let plate_selected = state.workspace.outline.selected.as_ref() == Some(&plate.id);
    let peers: Vec<(ItemRef, bool)> = layout
        .iter()
        .flat_map(|child| match child {
            Child::Group(_, members) => members.clone(),
            Child::Section(section) => vec![*section],
        })
        .map(|section| {
            let item = section_ref(section);
            let selected = plate_selected && state.prepare.selection.contains(&item);
            (item, selected)
        })
        .collect();
    let mut at = 0;
    let mut next = |section: &SectionSpan, search: &str, all: bool| {
        let node = section_node(state, query, search, row, section, &peers, at, all);
        at += 1;
        TreeNodeVm::item(node)
    };
    layout
        .iter()
        .map(|child| match child {
            Child::Group(group, members) => {
                let search = format!("{parent} {}", group.name);
                let group_hit = hits(query, &search);
                let sections: Vec<TreeNodeVm> =
                    members.iter().map(|member| next(member, &search, all || group_hit)).collect();
                let items = members.iter().map(|member| section_ref(member)).collect();
                TreeNodeVm::item(group_node(state, row, group, (group_hit, all), items, sections))
            }
            Child::Section(section) => next(section, parent, all),
        })
        .collect()
}

/// A named group of an operation's toolpaths (`members`, drawn as `sections`): a click selects
/// them, with their operation; renamed in place, ungrouped from its row and its menu. It shows as
/// the search says (`hit` by its own words, `all` by a row over it).
pub(super) fn group_node(
    state: &AppState,
    row: &OperationRow<'_>,
    group: &Group,
    (hit, all): (bool, bool),
    members: Vec<ItemRef>,
    sections: Vec<TreeNodeVm>,
) -> TreeItemVm {
    let plate = row.plate;
    let id = &plate.id;
    let mut items = vec![row.item.clone()];
    items.extend(members);
    let ungrouped: Vec<Group> = plate.groups.iter().filter(|item| item.id != group.id).cloned().collect();
    let ungroup = action(
        state,
        format!("Ungroup {}", group.name),
        Command::Edit(Edit::GroupsSet { setup: id.clone(), groups: ungrouped }),
    )
    .with_icon(IconId::Ungroup);
    let target = GroupTarget { setup: id.clone(), group: group.id.clone(), groups: plate.groups.clone() };
    let selection = ItemRef::Group { setup: id.clone(), group: group.id.clone() };
    let plate_selected = state.workspace.outline.selected.as_ref() == Some(id);
    let mut node = TreeItemVm::new(RowId::group(id, &group.id), IconId::Folder, group.name.clone());
    node.rename = Some(TextFieldVm::new("Group Name", group.name.clone(), TextTarget::Group(target)));
    node.actions =
        vec![TreeActionVm::Rename(format!("Rename {}", group.name)), TreeActionVm::Action(ungroup.clone())];
    node.menu = vec![MenuEntryVm::Rename("Rename".to_owned()), entry(&ungroup, "Ungroup")];
    node.muted = row.operation.suppressed;
    node.selected = plate_selected && state.prepare.selection.contains(&selection);
    node.select = Some(select_items(id, items));
    node.shown = shown(all, hit || sections.iter().any(TreeNodeVm::shown));
    node.children = sections;
    node
}

/// A toolpath of an operation, the `at`th of its `peers`: its tool in the tool column; selected
/// alone, by range (Shift) or toggled (⌘), always with its operation.
#[allow(clippy::too_many_arguments)]
pub(super) fn section_node(
    state: &AppState,
    query: &str,
    parent: &str,
    row: &OperationRow<'_>,
    section: &SectionSpan,
    peers: &[(ItemRef, bool)],
    at: usize,
    all: bool,
) -> TreeItemVm {
    let plate = row.plate;
    let id = &plate.id;
    // A probing operation runs its one probe, which its own row shows.
    let tool = section.tool.filter(|_| row.operation.kind != OperationKind::Probing).map(|number| {
        let (tool, text) = setup_tool(state, plate, Some(number));
        TreeToolVm { picture: tool.and_then(tool_library::picture), text, more: None }
    });
    let matched = hits(query, &format!("{parent} {}", section.name));
    let mut node =
        TreeItemVm::new(RowId::section(id, &section.id), section_icon(section.kind), section.name.clone());
    node.value = tool.map(TreeValueVm::Tool);
    node.muted = row.operation.suppressed;
    node.selected = peers.get(at).is_some_and(|(_, selected)| *selected);
    node.select = Some(peer_select(id, &row.item, row.selected, peers, at));
    node.shown = shown(all, matched);
    node
}

/// What suppressing some of an operation's paths emits: its toolpath's paths, as it has them.
pub(super) struct PathSuppression<'a> {
    plate: &'a SetupId,
    operation: &'a OperationId,
    paths: &'a openspindle_ports::OperationParts,
}

impl PathSuppression<'_> {
    /// Suppresses the paths `keep` names (by index and whether it is suppressed now), with the
    /// points that match no path kept.
    fn suppress(&self, keep: impl Fn(usize, bool) -> bool) -> Command {
        let chosen = self
            .paths
            .points
            .iter()
            .zip(&self.paths.suppressed)
            .enumerate()
            .filter(|(at, (_, suppressed))| keep(*at, **suppressed))
            .map(|(_, (point, _))| *point);
        Command::Edit(Edit::OperationSuppressParts {
            setup: self.plate.clone(),
            operation: self.operation.clone(),
            points: self.paths.unmatched.iter().copied().chain(chosen).collect(),
        })
    }
}

/// The "Paths" row of an operation whose toolpath has paths, with its paths; `all` while a row
/// over it matches by its own words.
pub(super) fn paths_node(
    state: &AppState,
    query: &str,
    parent: &str,
    row: &OperationRow<'_>,
    data: &Arc<ToolpathData>,
    all: bool,
) -> Option<TreeItemVm> {
    let (plate, operation) = (row.plate, row.operation);
    let paths = data.parts.iter().find(|paths| paths.operation == operation.id)?;
    let count = paths.points.len();
    if count == 0 {
        return None;
    }
    let suppressed = paths.suppressed.iter().filter(|suppressed| **suppressed).count();
    let id = &plate.id;
    let op = &operation.id;
    let suppression = PathSuppression { plate: id, operation: op, paths };
    let search = format!("{parent} Paths");
    let hit = hits(query, &search);
    let plate_selected = state.workspace.outline.selected.as_ref() == Some(id);
    let invert = action(state, "Invert Suppressed Paths", suppression.suppress(|_, suppressed| !suppressed));
    let unsuppress_all = action(
        state,
        "Unsuppress All Paths",
        Command::Edit(Edit::OperationSuppressParts {
            setup: id.clone(),
            operation: op.clone(),
            points: Vec::new(),
        }),
    );
    let unsuppress_all =
        refused_unless(unsuppress_all, !operation.suppressed_parts.is_empty(), "No path is suppressed.");
    let menu = vec![MenuEntryVm::action(invert.clone()), MenuEntryVm::action(unsuppress_all.clone())];
    // Suppressing one path, or running it alone, is allowed as inverting them is.
    let path_action =
        |label: &str, command: Command| ActionVm::new(label, command, invert.availability.clone());
    let items: Vec<ItemRef> = (0..count)
        .map(|at| ItemRef::Path {
            setup: id.clone(),
            operation: op.clone(),
            index: u32::try_from(at).unwrap_or(u32::MAX),
        })
        .collect();
    let peers: Vec<(ItemRef, bool)> = items
        .into_iter()
        .map(|item| {
            let selected = plate_selected && state.prepare.selection.contains(&item);
            (item, selected)
        })
        .collect();
    let children: Vec<TreeNodeVm> = (0..count)
        .map(|at| {
            let label = format!("Path {}", at + 1);
            let is_suppressed = paths.suppressed.get(at).copied().unwrap_or(false);
            let toggle = match is_suppressed {
                true => "Unsuppress",
                false => "Suppress",
            };
            let suppress =
                path_action(toggle, suppression.suppress(|each, suppressed| suppressed != (each == at)));
            let only = path_action("Run Only This Path", suppression.suppress(|each, _| each != at));
            let mut node = TreeItemVm::new(RowId::path(id, op, at), IconId::Spline, label.clone());
            node.menu = [MenuEntryVm::action(suppress), MenuEntryVm::action(only), MenuEntryVm::Separator]
                .into_iter()
                .chain(menu.iter().cloned())
                .collect();
            node.muted = is_suppressed || operation.suppressed;
            node.selected = peers.get(at).is_some_and(|(_, selected)| *selected);
            node.select = Some(peer_select(id, &row.item, row.selected, &peers, at));
            node.shown = shown(all || hit, hits(query, &format!("{search} {label}")));
            TreeNodeVm::item(node)
        })
        .collect();
    let mut node = TreeItemVm::new(RowId::paths(id, op), IconId::Spline, "Paths");
    node.badge = Some(BadgeVm::count(count - suppressed, "path", "paths"));
    node.menu = menu;
    node.muted = operation.suppressed;
    node.open = false;
    node.shown = shown(all, hit || children.iter().any(TreeNodeVm::shown));
    node.children = children;
    Some(node)
}
