//! Settings › PCB: the pcb2gcode executable (chosen or cleared in its field), its version while
//! it is ready, else what to do and Check Again.

use egui::Ui;
use openspindle_present::{IconId, PcbSettingsVm};

use crate::Intents;
use crate::theme::{self, width};
use crate::widgets::{
    ButtonSize, ButtonVariant, Control, action_button, action_icon_button, error_text, field_row, muted,
    reading, readonly_field_or,
};

pub fn show(ui: &mut Ui, vm: &PcbSettingsVm, out: &mut Intents) {
    field_row(ui, vm.label, None, Control::Fixed(width::SELECT), |ui| {
        let font = theme::regular(theme::size::XS);
        readonly_field_or(ui, &vm.executable, vm.placeholder, font, |ui| {
            let (variant, size) = (ButtonVariant::Ghost, ButtonSize::Xs);
            action_icon_button(ui, IconId::FolderOpen, &vm.choose, variant, size, out);
            if let Some(clear) = &vm.clear {
                action_icon_button(ui, IconId::X, clear, variant, size, out);
            }
        });
    });
    if let Some(version) = &vm.version {
        reading(ui, version);
    }
    if let Some(notice) = &vm.notice {
        muted(ui, notice);
    }
    if let Some(check) = &vm.check {
        action_button(ui, check, ButtonVariant::Outline, out);
    }
    if let Some(error) = &vm.error {
        error_text(ui, error);
    }
}
