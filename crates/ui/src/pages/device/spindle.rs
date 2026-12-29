//! The Spindle card (P07): the target speed with Set Speed and Stop, and the actual speed.

use egui::{Id, Ui};
use openspindle_present::SpindleVm;

use crate::theme::line;
use crate::widgets::{ButtonVariant, CardSize, Control, card, card_header, number_submit_row, reading};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &SpindleVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        let id = Id::unique(ids::SPINDLE_TARGET);
        number_submit_row(
            ui,
            id,
            &vm.target,
            &vm.start,
            ButtonVariant::Default,
            &[&vm.stop],
            Control::Fill,
            out,
        );
        // A row of text as tall as its line, not as a control.
        ui.spacing_mut().interact_size.y = line::ROW;
        reading(ui, &vm.actual);
    });
}
