//! The machine diagnosis' view models: findings as alerts.

use super::AlertVm;

/// What is wrong with the connected machine, an alert each (an error's or a warning's, with its
/// icon, its title, then what it means and what to do as paragraphs, and what resolves it: Unlock,
/// Reset (asks first), Stop or Read Switches, each with its icon, pending while it is sent and
/// not answered); nothing is drawn without one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosisVm {
    pub findings: Vec<AlertVm>,
}
