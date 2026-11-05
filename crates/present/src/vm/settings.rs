//! The Settings dialog's view models (P24): its General and Privacy sections; Settings › Z1
//! Simulator is P14's and Settings › PCB P23's.

use super::{ActionVm, FieldVm, PcbSettingsVm, SimulatorSettingsVm, StatusLineVm, ToggleVm};
use crate::icon::IconId;

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsVm {
    pub title: &'static str,
    /// The sidebar's pages, in order: General, PCB, and Privacy where errors can be reported.
    pub pages: Vec<SettingsPageVm>,
    pub general: GeneralSettingsVm,
    pub privacy: Option<PrivacySettingsVm>,
    pub simulator: SimulatorSettingsVm,
    pub pcb: PcbSettingsVm,
    pub close: ActionVm,
}

/// A page of the Settings dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsPage {
    General,
    Pcb,
    Privacy,
}

/// A page in the Settings dialog's sidebar: its label (the page's heading too) and icon.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPageVm {
    pub page: SettingsPage,
    pub label: &'static str,
    pub icon: IconId,
}

/// Settings › General.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneralSettingsVm {
    /// "Appearance": System, Light, Dark.
    pub appearance: FieldVm,
    /// "Log Level": Error, Warning, Info, Debug, Trace.
    pub log_level: FieldVm,
    pub notifications: Option<NotificationSettingsVm>,
    /// Why the last change was not saved.
    pub error: Option<String>,
}

/// The system's current notification permission, with a route to its settings where available.
#[derive(Clone, Debug, PartialEq)]
pub struct NotificationSettingsVm {
    pub label: &'static str,
    pub hint: &'static str,
    pub status: StatusLineVm,
    pub open: Option<ActionVm>,
}

/// Settings › Privacy, only where errors can be reported at all.
#[derive(Clone, Debug, PartialEq)]
pub struct PrivacySettingsVm {
    /// "Send Error Reports Automatically".
    pub report_automatically: ToggleVm,
    /// Why the last change was not saved.
    pub error: Option<String>,
}
