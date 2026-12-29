//! Arranging: Move takes the one stock or fixture selected on the selected setup, when it can
//! move.

use openspindle_ports::composition::{Category, NodeId};
use openspindle_ports::{Availability, ItemRef, ProjectReason, SetupId};

use crate::state::AppState;

/// The selected stock or fixture, as arranging takes it: the occurrence it moves.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangeTarget {
    pub setup: SetupId,
    pub item: NodeId,
    /// Why it cannot move; None when it can.
    pub fixed: Option<String>,
    /// Whether a fixture is grounded; None for what is never grounded.
    pub locked: Option<bool>,
}

/// The one stock or fixture selected on the selected setup; none for anything else.
pub fn arrange_target(state: &AppState) -> Option<ArrangeTarget> {
    let outline = &state.workspace.outline;
    let selected = outline.selected.as_ref()?;
    let [only] = state.prepare.selection.as_slice() else { return None };
    if only.setup() != selected {
        return None;
    }
    let plate = outline.setup(selected)?;
    let ItemRef::Node { node, .. } = only else { return None };
    if !node.node.is_root() {
        return None;
    }
    let item = node.occurrence.clone();
    if plate.is_stock(&item) {
        return Some(ArrangeTarget { setup: plate.id.clone(), item, fixed: None, locked: None });
    }
    let found = plate.use_node(item.as_str()).filter(|found| found.is(Category::Fixture))?;
    // As the domain refuses moving it: a grounded one until it is ungrounded.
    let fixed = found.grounded.then(|| format!("{} is grounded. Unground it to move it.", found.name));
    Some(ArrangeTarget { setup: plate.id.clone(), item, fixed, locked: Some(found.grounded) })
}

/// Whether Move can be turned on: for a selected item that can move.
pub(super) fn move_tool(state: &AppState) -> Availability {
    match arrange_target(state) {
        None => Availability::unavailable(ProjectReason::SelectToMove),
        Some(ArrangeTarget { fixed: Some(reason), .. }) => Availability::unavailable(reason),
        Some(_) => Availability::allowed(),
    }
}
