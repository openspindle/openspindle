//! "Tool Change" (a question): the tool to install, its slot when the tool is unknown, and
//! Tool Installed; closing the dialog leaves the machine waiting.

use egui::Ui;
use openspindle_present::ToolChangeDialogVm;

use super::{footer, header};
use crate::Intents;
use crate::widgets::{self, AlertVariant, ButtonVariant};

pub fn show(ui: &mut Ui, vm: &ToolChangeDialogVm, out: &mut Intents) {
    header(ui, vm.title, None);
    if let Some(tool) = &vm.tool {
        widgets::tool_card(ui, tool, out);
    }
    if let Some(note) = &vm.note {
        widgets::alert(ui, AlertVariant::Default, None, None, Some(note));
    }
    footer(ui, &[&vm.confirm], ButtonVariant::Default, out);
}
