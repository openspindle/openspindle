//! Save as anchor: the Job page's button once a 3D probing found its corner
//! or centre. Its dialog is the dialog host's (`shell::dialogs::save_anchor`).

use egui::Ui;
use openspindle_present::SaveAnchorVm;

use crate::Intents;
use crate::widgets::{self, ButtonSize, ButtonVariant};

/// The outline `size="sm"` button that opens the dialog.
pub fn show(ui: &mut Ui, vm: &SaveAnchorVm, out: &mut Intents) {
    let Some(action) = &vm.action else { return };
    widgets::action_button_sized(ui, action, ButtonVariant::Outline, ButtonSize::Sm, 0.0, out);
}
