//! The AI agents dialog: the switch that lets agents reach the app, the agents connected, and
//! installing OpenSpindle in AI apps.

use super::{ActionVm, InstallRowVm, ToggleVm};

#[derive(Clone, Debug, PartialEq)]
pub struct AgentsVm {
    /// "AI Agents".
    pub title: &'static str,
    pub close: ActionVm,
    /// "Allow AI Agents", explained by its hint.
    pub allow: ToggleVm,
    /// Why the control channel did not start.
    pub error: Option<String>,
    /// The connected agents' names.
    pub clients: Vec<String>,
    pub claude_desktop: InstallRowVm,
    pub claude_code: InstallRowVm,
}
