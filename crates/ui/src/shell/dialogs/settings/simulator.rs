//! Settings › General's Z1 Simulator switch.

use egui::Ui;
use openspindle_present::SimulatorSettingsVm;

use crate::Intents;
use crate::widgets::{error_text, toggle_row};

pub fn show(ui: &mut Ui, vm: &SimulatorSettingsVm, out: &mut Intents) {
    if let Some(toggle) = &vm.switch {
        toggle_row(ui, toggle, out);
    }
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
}
