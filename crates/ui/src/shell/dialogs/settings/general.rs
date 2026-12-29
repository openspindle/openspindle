//! Settings › General: Appearance, Log Level and the Z1 Simulator switch.

use egui::{Id, Ui};
use openspindle_present::GeneralSettingsVm;
use openspindle_present::SimulatorSettingsVm;

use super::simulator;
use crate::theme::width;
use crate::widgets::{ButtonVariant, Control, action_button, error_text, field_row, field_vm, status_text};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &GeneralSettingsVm, simulator: &SimulatorSettingsVm, out: &mut Intents) {
    let control = Control::Fixed(width::SELECT);
    field_vm(ui, Id::unique(ids::SETTINGS).with("appearance"), &vm.appearance, control, out);
    field_vm(ui, Id::unique(ids::SETTINGS).with("log-level"), &vm.log_level, control, out);
    if let Some(notifications) = &vm.notifications {
        // The status, and after it the way to the system's settings, in the row's control.
        field_row(ui, notifications.label, Some(notifications.hint), Control::Fill, |ui| {
            if let Some(open) = &notifications.open {
                action_button(ui, open, ButtonVariant::Outline, out);
            }
            status_text(ui, &notifications.status);
        });
    }
    simulator::show(ui, simulator, out);
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
}
