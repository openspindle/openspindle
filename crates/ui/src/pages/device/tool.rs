//! The Tool card: the tool chosen (the one the machine holds until another is chosen) as its tool
//! card (opening the tool library), with Set Tool Number and Tool Change in its header; and the probing flow's Tool
//! Selection, the card alone.

use egui::Ui;
use openspindle_present::{ActionVm, DeviceToolVm, ToolSelectionVm};

use crate::Intents;
use crate::widgets::{self, ButtonSize, ButtonVariant, CardSize, action_button_sized, card, card_header};

pub fn show(ui: &mut Ui, vm: &DeviceToolVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        widgets::tool_card(ui, &vm.card, out);
        installed(ui, vm.installed.as_ref(), out);
    });
}

/// The flow's Tool Selection: the tool card, and "Tool Installed" while the machine waits for it.
pub(crate) fn selection(ui: &mut Ui, vm: &ToolSelectionVm, out: &mut Intents) {
    widgets::tool_card(ui, &vm.card, out);
    installed(ui, vm.installed.as_ref(), out);
}

/// "Tool Installed" (`size="sm"`, at the start) while a manual machine waits for the tool.
fn installed(ui: &mut Ui, installed: Option<&ActionVm>, out: &mut Intents) {
    if let Some(installed) = installed {
        action_button_sized(ui, installed, ButtonVariant::Default, ButtonSize::Sm, 0.0, out);
    }
}
