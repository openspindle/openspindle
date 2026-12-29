//! The selected operation's inspector, in place of the setup's: what is wrong with it, then its
//! groups of fields (its name, flags and source's editor, its tools), then the work under way.

use egui::Ui;
use openspindle_present::OperationInspectorVm;

use crate::Intents;
use crate::widgets::{self, Control, FIELD_GAP};

pub fn show(ui: &mut Ui, vm: &OperationInspectorVm, out: &mut Intents) {
    let id = super::id("inspector.operation").with(&vm.setup).with(&vm.operation);
    widgets::inspector_panel(ui, id, &vm.title, FIELD_GAP, |ui| {
        for alert in &vm.alerts {
            widgets::alert_vm(ui, alert, out);
        }
        widgets::field_groups(ui, id.with("fields"), &vm.groups, Control::Fill, out);
        if let Some(updating) = &vm.updating {
            widgets::busy(ui, updating);
        }
    });
}
