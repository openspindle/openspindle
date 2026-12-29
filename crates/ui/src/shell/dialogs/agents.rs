//! AI agents: the switch that lets agents reach the app, the agents connected, and installing
//! OpenSpindle in AI apps, a row each.

use egui::Ui;
use openspindle_present::AgentsVm;

use super::header;
use crate::Intents;
use crate::widgets::{self, BadgeVariant, error_text, install_row, separator, toggle_row};

pub fn show(ui: &mut Ui, vm: &AgentsVm, out: &mut Intents) {
    header(ui, vm.title, None);
    toggle_row(ui, &vm.allow, out);
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
    if !vm.clients.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for client in &vm.clients {
                widgets::badge(ui, client, BadgeVariant::Secondary);
            }
        });
    }
    separator(ui);
    install_row(ui, &vm.claude_desktop, out);
    install_row(ui, &vm.claude_code, out);
}
