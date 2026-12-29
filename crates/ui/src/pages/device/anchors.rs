//! The Anchors card: where the machine stores its anchors, on the machine and on the bed; Edit,
//! Probe Anchor and Read Anchors in its header; the machine positions while they are edited, a
//! notice while the setups are on a machine model that comes with the app, the machine model's bed
//! offset and the anchors the user added to it. The write's confirmation is a dialog of the host.

use egui::{Align, Id, Layout, Ui, Vec2};
use openspindle_present::{AddedAnchorsVm, AnchorFieldsVm, AnchorFormVm, AnchorsVm, Severity, StatusLineVm};

use crate::theme::space;
use crate::widgets::{
    self, AxesLayout, ButtonSize, ButtonVariant, CardSize, Control, action_button_sized, axes_field, card,
    card_header, field_group, status_text,
};
use crate::{Intents, ids};

/// The form's actions.
const ACTION_SIZE: ButtonSize = ButtonSize::Sm;

pub fn show(ui: &mut Ui, vm: &AnchorsVm, out: &mut Intents) {
    let id = Id::unique(ids::ANCHOR_FIELDS);
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        if let Some(form) = &vm.form {
            positions(ui, id, form, out);
        } else if let Some(table) = &vm.table {
            widgets::table(ui, id.with("table"), table, out);
        }
        if let Some(notice) = &vm.notice {
            widgets::alert_vm(ui, notice, out);
        }
        if let Some(offset) = &vm.bed_offset {
            axes_field(ui, id.with("bed offset"), offset, AxesLayout::Row, &[], out);
        }
        if let Some(added) = &vm.added {
            added_anchors(ui, Id::unique(ids::ADDED_ANCHORS), added, out);
        }
        if let Some(error) = &vm.error {
            status_text(ui, &StatusLineVm::led(Severity::Error, error.as_str()));
        }
    });
}

/// The machine positions to write: typed, or taken from where the machine is; Cancel and Write
/// Anchors at the end (`flex justify-end gap-2`).
fn positions(ui: &mut Ui, id: Id, vm: &AnchorFormVm, out: &mut Intents) {
    for anchor in &vm.anchors {
        ui.push_id(&anchor.id, |ui| anchor_fields(ui, id, anchor, out));
    }
    let row = Vec2::new(ui.available_width(), ACTION_SIZE.height());
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        action_button_sized(ui, &vm.write, ButtonVariant::Default, ACTION_SIZE, 0.0, out);
        action_button_sized(ui, &vm.cancel, ButtonVariant::Ghost, ACTION_SIZE, 0.0, out);
    });
}

/// An anchor's row: its machine X and Y, and Use Position at their end.
fn anchor_fields(ui: &mut Ui, id: Id, vm: &AnchorFieldsVm, out: &mut Intents) {
    let locate = std::slice::from_ref(&vm.locate);
    axes_field(ui, id.with(&vm.id), &vm.position, AxesLayout::Row, locate, out);
}

/// The anchors the user added: the legend with Add Anchor at its end, then a row each.
fn added_anchors(ui: &mut Ui, id: Id, vm: &AddedAnchorsVm, out: &mut Intents) {
    field_group(ui, id.with("legend"), &vm.legend, Control::Fill, out);
    widgets::table(ui, id.with("table"), &vm.table, out);
}
