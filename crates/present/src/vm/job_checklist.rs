//! The run checklist's view model (P03).

use super::ItemRowVm;

/// The checks before a job, in order: each a row led by its status's icon, its reason and the
/// problems behind it as issues under it, its fix the button of the first.
#[derive(Clone, Debug, PartialEq)]
pub struct JobChecklistVm {
    pub checks: Vec<ItemRowVm>,
}
