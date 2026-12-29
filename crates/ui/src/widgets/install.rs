//! A row installing something of OpenSpindle's in another app (`InstallRowVm`): the AI Agents
//! dialog's apps and the Autodesk Fusion dialog's add-in.

use egui::{Align, Layout, RectAlign, Ui, Vec2};
use openspindle_present::{IconId, InstallRowVm};

use super::{ButtonSize, ButtonVariant, action_button, field_label, icon_button, muted, tooltip};
use crate::{Intents, theme};

/// Its name at the start, at the end its state and Install (Update, Reinstall), and Copy where it can be set
/// up only by hand. Install is pending while it installs (its action's availability).
pub fn install_row(ui: &mut Ui, vm: &InstallRowVm, out: &mut Intents) {
    let row = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        field_label(ui, vm.name, None);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(install) = &vm.install {
                action_button(ui, install, ButtonVariant::Outline, out);
            }
            if let Some(state) = vm.state {
                muted(ui, state);
            }
            if let Some(copy) = &vm.copy {
                let response =
                    icon_button(ui, IconId::Copy, vm.copy_label, ButtonVariant::Ghost, ButtonSize::Sm);
                if response.clicked() {
                    ui.ctx().copy_text(copy.clone());
                }
                tooltip(response, vm.copy_label, RectAlign::TOP);
            }
        });
    });
}
