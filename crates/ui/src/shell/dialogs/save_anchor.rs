//! "Save as Anchor": which anchor keeps the position a
//! 3D probing found, whether the others follow the first, what changes, Cancel and Save.

use egui::{Id, Ui};
use openspindle_present::SaveAsAnchorVm;

use super::{footer, header};
use crate::theme::width;
use crate::widgets::{self, ButtonVariant, Control, field_row, value_table};
use crate::{Intents, ids};

pub fn show(ui: &mut Ui, vm: &SaveAsAnchorVm, out: &mut Intents) {
    header(ui, vm.title, None);
    let anchor = &vm.anchor;
    field_row(ui, &anchor.label, anchor.hint.as_deref(), Control::Fixed(width::SELECT), |ui| {
        let id = Id::unique(ids::DIALOG).with("save_anchor.choice");
        widgets::action_select(ui, id, None, anchor, width::SELECT, out);
    });
    if let Some(follow) = &vm.follow {
        widgets::check_field(ui, follow, out);
    }
    value_table(ui, vm.columns, vm.changes.iter().map(|c| (c.label.as_str(), c.value.as_str())));
    footer(ui, &[&vm.cancel, &vm.save], ButtonVariant::Default, out);
}
