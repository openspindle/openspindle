//! A setup as it machines, without its suppressed operations.

use std::borrow::Cow;

use super::setup::Setup;
use crate::operations::operation::Operation;
use crate::tools::tool_table::prune_tools;

/// Whether an operation is left out of what its setup machines.
pub fn is_suppressed(operation: &Operation) -> bool {
    operation.suppressed == Some(true)
}

/// A setup as it machines: without its suppressed operations, and its tool table without the
/// entries only they bind (numbers stay as they are). What compiles, runs and exports a setup,
/// and what checks it, reads this; editing reads the setup itself. The setup itself while
/// nothing is suppressed. (The keeps one projection per setup object; callers here cache it
/// themselves where they need to.)
pub fn active_setup(plate: &Setup) -> Cow<'_, Setup> {
    if !plate.operations.iter().any(is_suppressed) {
        return Cow::Borrowed(plate);
    }
    let mut filtered = plate.clone();
    filtered.operations.retain(|operation| !is_suppressed(operation));
    Cow::Owned(prune_tools(filtered))
}
