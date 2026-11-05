//! The selection bar: what the toolpaths selected together can be (grouped, moved to another
//! setup).

use super::super::action;
use crate::icon::IconId;
use crate::vm::{ActionVm, SelectionBarVm};
use openspindle_app::{AppState, Command, PrepareCmd, SelectMode};

use crate::vm::Availability;
use openspindle_ports::{Edit, Group, ItemRef, SectionSpan, SetupId, SetupOutline, ToolpathData};
use std::collections::HashSet;
use std::sync::Arc;

use super::*;

/// The sections selected in the tree on the selected setup, in program order, and the plan they
/// are of.
pub(super) fn selected_sections(
    state: &AppState,
) -> Option<(&SetupOutline, &Arc<ToolpathData>, Vec<&SectionSpan>)> {
    let plate = state.workspace.outline.selected_setup()?;
    let data = toolpath(state, &plate.id)?;
    let selection = &state.prepare.selection;
    let selected = shown_sections(plate, data)
        .into_iter()
        .filter(|section| {
            selection.iter().any(|item| match item {
                ItemRef::Section { setup: of, section: id, .. } => of == &plate.id && id == &section.id,
                _ => false,
            })
        })
        .collect();
    Some((plate, data, selected))
}

/// Group and Clear, while two or more sections are selected.
pub(super) fn selection_bar(state: &AppState) -> Option<SelectionBarVm> {
    let (plate, data, selected) = selected_sections(state)?;
    if selected.len() < 2 {
        return None;
    }
    let groupable = groupable(plate, data, &selected);
    let operation = data.operations.get(usize::from(selected[0].operation))?;
    let keep = Command::Prepare(PrepareCmd::Select {
        items: vec![ItemRef::Operation { setup: plate.id.clone(), operation: operation.id.clone() }],
        mode: SelectMode::Replace,
    });
    let taken = |id: &str| plate.groups.iter().any(|group| group.id == id);
    let id =
        (plate.groups.len() + 1..).map(|n| format!("group-{n}")).find(|id| !taken(id)).unwrap_or_default();
    let mut groups = plate.groups.clone();
    groups.push(Group {
        id,
        name: format!("Group {}", plate.groups.len() + 1),
        section_ids: selected.iter().map(|section| section.id.clone()).collect(),
    });
    let group = action(state, "Group", Command::Edit(Edit::GroupsSet { setup: plate.id.clone(), groups }))
        .then(keep.clone())
        .with_icon(IconId::Folder)
        .with_tooltip("Group the Selected Sections")
        .refused_for((!groupable).then_some("Select adjacent, ungrouped sections of one operation"));
    Some(SelectionBarVm {
        count: format!("{} selected", selected.len()),
        group,
        clear: action(state, "Clear", keep),
    })
}

/// Whether the selected sections can form a new group: adjacent among the rows of one operation,
/// none grouped yet.
pub(super) fn groupable(plate: &SetupOutline, data: &ToolpathData, selected: &[&SectionSpan]) -> bool {
    let Some(first) = selected.first() else {
        return false;
    };
    if selected.iter().any(|section| section.operation != first.operation) {
        return false;
    }
    let shown = shown_sections(plate, data);
    let peers: Vec<&SectionSpan> =
        shown.iter().copied().filter(|section| section.operation == first.operation).collect();
    let mut at: Vec<usize> =
        selected.iter().filter_map(|section| peers.iter().position(|peer| peer.id == section.id)).collect();
    at.sort_unstable();
    let contiguous = at.windows(2).all(|pair| pair[1] == pair[0] + 1);
    let grouped: HashSet<String> =
        live_groups(&plate.groups, &shown).into_iter().flat_map(|group| group.section_ids).collect();
    contiguous && at.len() == selected.len() && selected.iter().all(|section| !grouped.contains(&section.id))
}

/// Whether an operation on `setup` can move to any of `setups` (its `targets`, in order): refused
/// without another, else for why the first other refuses while they all do.
pub(super) fn move_to_availability(
    plates: &[SetupOutline],
    plate: &SetupId,
    targets: &[ActionVm],
) -> Availability {
    let mut others =
        plates.iter().zip(targets).filter(|(other, _)| other.id != *plate).map(|(_, target)| target);
    match (targets.iter().any(ActionVm::enabled), others.next()) {
        (true, _) => Availability::allowed(),
        (false, Some(other)) => other.availability.clone(),
        (false, None) => Availability::unavailable("There is no other setup to move it to."),
    }
}
