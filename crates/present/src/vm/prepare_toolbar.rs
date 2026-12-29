//! The Prepare toolbar's view model (P19): icon-only tools over the 3D view, each named by its
//! label with what it does (or why it is unavailable) in its tooltip, and the design rule results
//! card.

use super::{ActionVm, BadgeVm, DesignRuleResultsVm};

/// The tools over the 3D view: moving and locking what is selected (pressed while on), Probing
/// and PCB, then checking the selected setup's design rules and the workspace settings.
#[derive(Clone, Debug, PartialEq)]
pub struct PrepareToolbarVm {
    pub move_tool: ActionVm,
    pub lock_tool: ActionVm,
    pub probing: ActionVm,
    pub pcb: ActionVm,
    pub check: ActionVm,
    /// On the check button: how many errors and warnings the selected setup's program has, red
    /// with an error, else yellow; None without any.
    pub check_badge: Option<BadgeVm>,
    pub settings: ActionVm,
    /// The design rule results over the view's top right, while they show.
    pub results: Option<DesignRuleResultsVm>,
}
