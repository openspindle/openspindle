//! A row installing something of OpenSpindle's in another app: OpenSpindle in an AI app (the AI
//! Agents dialog), its add-in in Autodesk Fusion (the Fusion dialog).

use super::ActionVm;

/// One install's row: its name, then Install or Update, or "Installed".
#[derive(Clone, Debug, PartialEq)]
pub struct InstallRowVm {
    /// "Claude Desktop", "Claude Code", "OpenSpindle Add-In".
    pub name: &'static str,
    /// "Installed", or "Looking…" until the host has looked.
    pub state: Option<&'static str>,
    /// Install or Update; unavailable, with the reason, where it cannot be installed.
    pub install: Option<ActionVm>,
    /// What copying gives, to set it up by hand, where it cannot be installed here.
    pub copy: Option<String>,
    /// The Copy button's tooltip ("Copy Command").
    pub copy_label: &'static str,
}
