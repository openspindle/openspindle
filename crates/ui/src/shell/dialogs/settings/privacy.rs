//! Settings › Privacy: whether errors are reported automatically.

use egui::Ui;
use openspindle_present::PrivacySettingsVm;

use crate::Intents;
use crate::widgets::{error_text, toggle_row};

pub fn show(ui: &mut Ui, vm: &PrivacySettingsVm, out: &mut Intents) {
    toggle_row(ui, &vm.report_automatically, out);
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
}
