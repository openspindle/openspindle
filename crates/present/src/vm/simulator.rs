//! The built-in simulator's view models (P14): the Device Simulator card and Settings' switch.

use super::{HeaderVm, SelectFieldVm, ToggleVm};

/// The Device page's Simulator card: how fast the app's own
/// simulator moves, shown only while it is the connected device.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulatorVm {
    pub visible: bool,
    /// "Simulator".
    pub header: HeaderVm,
    /// "Speed", explained by its hint: "1×" … "20×", the current one selected.
    pub speed: SelectFieldVm,
    /// Why the last change was not made.
    pub error: Option<String>,
}

impl Default for SimulatorVm {
    /// Hidden: no simulator is the connected device.
    fn default() -> Self {
        Self {
            visible: false,
            header: HeaderVm::new(""),
            speed: SelectFieldVm::new("", Vec::new(), None),
            error: None,
        }
    }
}

/// Settings › General's simulator switch, named as its machine definition names it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SimulatorSettingsVm {
    /// None where the services have no simulator settings to show; its hint says where it runs.
    pub switch: Option<ToggleVm>,
    /// Why the change was not saved, or why it does not run.
    pub error: Option<String>,
}
