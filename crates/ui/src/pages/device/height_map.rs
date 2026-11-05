//! The Height map card: its title, Open, and the stored map's size and time.

use egui::Ui;
use openspindle_present::HeightMapVm;

use crate::Intents;
use crate::widgets::{CardSize, card, card_header};

pub fn show(ui: &mut Ui, vm: &HeightMapVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| card_header(ui, &vm.header, out));
}
