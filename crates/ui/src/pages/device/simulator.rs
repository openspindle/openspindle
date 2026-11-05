//! The Simulator card: how fast the app's own simulator moves, while it is the connected device.

use egui::{Id, Ui};
use openspindle_present::SimulatorVm;

use crate::widgets::{self, CardSize, Control, card, card_header, error_text, field_row};
use crate::{Intents, ids};

/// The speed select's width.
const SELECT_WIDTH: f32 = crate::theme::width::CONTROL_S;

pub fn show(ui: &mut Ui, vm: &SimulatorVm, out: &mut Intents) {
    if !vm.visible {
        return;
    }
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        let speed = &vm.speed;
        field_row(ui, &speed.label, speed.hint.as_deref(), Control::Fixed(SELECT_WIDTH), |ui| {
            let id = Id::unique(ids::SIMULATOR_SPEED);
            widgets::action_select_in(ui, id, None, speed, SELECT_WIDTH, true, out);
        });
        if let Some(error) = &vm.error {
            error_text(ui, error);
        }
    });
}
