//! The run checklist: the checks to do before a job, each a list row with its status icon, its
//! reason and its problems under it, and its fix on the first of them (P03).

use egui::Ui;
use openspindle_present::JobChecklistVm;

use crate::Intents;
use crate::theme::space;
use crate::widgets;

pub fn show(ui: &mut Ui, vm: &JobChecklistVm, out: &mut Intents) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        for check in &vm.checks {
            widgets::item_row(ui, check, out);
        }
    });
}
