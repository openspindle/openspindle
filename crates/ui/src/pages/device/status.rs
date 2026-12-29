//! The Status card (P07): the readings the machine reports, one row each.

use egui::Ui;
use openspindle_present::DeviceStatusVm;

use crate::theme::line;
use crate::widgets::{self, CardSize, card, reading};

pub fn show(ui: &mut Ui, vm: &DeviceStatusVm) {
    if vm.is_empty() {
        return;
    }
    card(ui, CardSize::Small, |ui| {
        // Rows of text as tall as their line, not as a control.
        ui.spacing_mut().interact_size.y = line::ROW;
        if let Some(loading) = &vm.loading {
            widgets::busy(ui, loading);
        }
        for row in &vm.readings {
            reading(ui, row);
        }
    });
}
