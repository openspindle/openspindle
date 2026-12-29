//! A question with its answers: saving before something replaces the project,
//! leaving a running job, quitting while one runs, zeroing, resetting the machine. The title and
//! its description, then the buttons, the confirming one last and
//! destructive when it destroys something.

use egui::Ui;
use openspindle_present::{ActionVm, ConfirmVm};

use super::{footer, header};
use crate::Intents;
use crate::widgets::ButtonVariant;

pub fn show(ui: &mut Ui, vm: &ConfirmVm, out: &mut Intents) {
    header(ui, &vm.title, Some(&vm.body));
    let actions: Vec<&ActionVm> = vm.actions.iter().collect();
    let primary = match vm.destructive {
        true => ButtonVariant::Destructive,
        false => ButtonVariant::Default,
    };
    footer(ui, &actions, primary, out);
}
