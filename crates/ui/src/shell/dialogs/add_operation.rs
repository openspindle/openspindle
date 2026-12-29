//! The Add operation dialog: its sources, PCB and Probing;
//! Probing shows its strategies here, with Back.

use egui::{Id, Ui};
use openspindle_present::AddOperationVm;

use super::{header, just_opened, probing};
use crate::theme::space;
use crate::widgets;
use crate::{Intents, ids};

/// Whether the Probing step shows ; a dialog opened again starts at its
/// sources.
const STEP: &str = "add_operation.probing";

pub fn show(ui: &mut Ui, vm: &AddOperationVm, out: &mut Intents) {
    let id = Id::unique(ids::DIALOG).with(STEP);
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    let chosen = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let probing_allowed = vm.probing.choose.as_ref().is_some_and(|choose| choose.allowed);
    let mut step = chosen && probing_allowed;
    if step {
        if probing::picker(ui, &vm.probing_step, Some(vm.back), out) {
            step = false;
        }
    } else {
        header(ui, vm.title, None);
        // The sources.
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::S4;
            widgets::item_row(ui, &vm.pcb, out);
            if widgets::item_row(ui, &vm.probing, out).clicked() && probing_allowed {
                step = true;
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(id, step));
}
