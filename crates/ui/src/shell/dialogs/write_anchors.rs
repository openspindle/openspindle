//! "Write Anchors": what changes, Cancel and Write Anchors.

use egui::Ui;
use openspindle_present::WriteAnchorsVm;

use super::{footer, header};
use crate::Intents;
use crate::widgets::{ButtonVariant, value_table};

pub fn show(ui: &mut Ui, vm: &WriteAnchorsVm, out: &mut Intents) {
    header(ui, vm.title, None);
    value_table(ui, vm.columns, vm.changes.iter().map(|c| (c.label.as_str(), c.value.as_str())));
    footer(ui, &[&vm.cancel, &vm.write], ButtonVariant::Default, out);
}
