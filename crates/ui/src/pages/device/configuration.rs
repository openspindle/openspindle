//! The Firmware configuration card: its title and Open, which opens the editor and reads the file.

use egui::Ui;
use openspindle_present::ConfigurationVm;

use crate::Intents;
use crate::widgets::{CardSize, card, card_header};

pub fn show(ui: &mut Ui, vm: &ConfigurationVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| card_header(ui, &vm.header, out));
}
