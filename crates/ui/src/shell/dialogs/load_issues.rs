//! The load issues dialog: what the stored libraries could not
//! read, by document, with where each unreadable copy was backed up.

use egui::{Id, ScrollArea, Ui};
use openspindle_present::LoadIssuesVm;

use super::{footer, header_vm};
use crate::theme;
use crate::widgets::{self, ButtonVariant};
use crate::{Intents, ids};

/// The list's tallest.
const LIST_HEIGHT: f32 = theme::width::LOAD_ISSUES_LIST;
/// Names the list's scroll area.
const LIST: &str = "load_issues.list";

pub fn show(ui: &mut Ui, vm: &LoadIssuesVm, out: &mut Intents) {
    header_vm(ui, &vm.header, out);
    ScrollArea::vertical().id_salt(Id::unique(ids::DIALOG).with(LIST)).max_height(LIST_HEIGHT).show(
        ui,
        |ui| {
            for document in &vm.documents {
                widgets::item_row(ui, document, out);
            }
        },
    );
    footer(ui, &[&vm.close], ButtonVariant::Default, out);
}
