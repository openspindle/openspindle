//! The Position card: an axis tile each, whose popover sets or zeroes that axis; Set Work Offset…
//! and Zero XYZ, which asks first.

use egui::{Id, Popup, Response, Ui};
use openspindle_present::{AxisVm, CoordinatesVm};

use crate::theme::{space, width};
use crate::widgets::{
    self, ButtonVariant, CardSize, Control, ReadoutSize, action_button, card, card_header, field_row,
    number_submit, readout_tile, readout_width, set_entry_text,
};
use crate::{Intents, ids};

/// The tiles' gap (`grid gap-2`), and the flow panel's narrower one.
const TILES_GAP: f32 = space::S2;

pub fn show(ui: &mut Ui, vm: &CoordinatesVm, out: &mut Intents) {
    card(ui, CardSize::Small, |ui| {
        card_header(ui, &vm.header, out);
        tiles(ui, vm, ReadoutSize::Lg, out);
    });
}

/// The card's contents in a narrow card of its own (the flow panel's): the tiles' top line a size
/// smaller.
pub(crate) fn body_in_a_row(ui: &mut Ui, vm: &CoordinatesVm, out: &mut Intents) {
    card_header(ui, &vm.header, out);
    tiles(ui, vm, ReadoutSize::Sm, out);
}

/// A tile each side by side, or one under the other where a column is too narrow for its values.
fn tiles(ui: &mut Ui, vm: &CoordinatesVm, size: ReadoutSize, out: &mut Intents) {
    ui.spacing_mut().item_spacing.x = TILES_GAP;
    let count = vm.axes.len().max(1) as f32;
    let column = (ui.available_width() - TILES_GAP * (count - 1.0)) / count;
    let fits = vm.axes.iter().all(|axis| column >= readout_width(ui, &axis.readout, size));
    match fits {
        true => {
            ui.columns(vm.axes.len().max(1), |columns| {
                for (column, axis) in columns.iter_mut().zip(&vm.axes) {
                    axis_tile(column, axis, size, out);
                }
            });
        }
        false => {
            ui.spacing_mut().item_spacing.y = TILES_GAP;
            for axis in &vm.axes {
                axis_tile(ui, axis, size, out);
            }
        }
    }
}

/// One axis: its readout; a click opens Set Work and Zero for it.
fn axis_tile(ui: &mut Ui, axis: &AxisVm, size: ReadoutSize, out: &mut Intents) {
    let id = field_id(axis).with("tile");
    let tile = readout_tile(ui, id, &axis.readout, size);
    // A click opens the popover empty with the field focused (`autoFocus`).
    let popup = Popup::default_response_id(&tile);
    if tile.clicked() && !Popup::is_id_open(ui.ctx(), popup) {
        set_entry_text(ui.ctx(), field_id(axis), "");
        ui.memory_mut(|m| m.request_focus(field_id(axis)));
    }
    popover(axis, &tile, out);
}

/// Set work and Zero for the tile's axis (`flex-col gap-2`).
fn popover(axis: &AxisVm, tile: &Response, out: &mut Intents) {
    widgets::popover(tile, width::POPOVER, |ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        popover_body(ui, axis, out);
    });
}

/// The field where the tool's work position is typed, salted with the axis.
fn field_id(axis: &AxisVm) -> Id {
    Id::unique(ids::TOUCH_OFF).with(axis.axis)
}

/// `Work X` with its hint: the field and Set; Zero X. Either closes the popover.
fn popover_body(ui: &mut Ui, axis: &AxisVm, out: &mut Intents) {
    let set = &axis.touch_off;
    let done = field_row(ui, &axis.label, Some(axis.hint), Control::Fill, |ui| {
        number_submit(ui, field_id(axis), &set.field, &set.set, ButtonVariant::Default, &[], out)
            .submitted
            .sent
    })
    .inner;
    let zero = action_button(ui, &axis.zero, ButtonVariant::Outline, out);
    if zero.clicked() || done {
        Popup::close_all(ui.ctx());
    }
}
