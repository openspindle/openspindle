//! A measurement field (the axis letter in its colour at
//! the start, the value right-aligned in the numeral face, the unit at the end) for a number to
//! send with a button. What is typed stays in UI memory, as [`entry`](super::entry) keeps it.

use egui::{Context, Id, Ui};
use openspindle_ports::Axis;

use super::axis::axis_letter;
use super::numeric::{EntryResponse, InputLook, entry_key, kept_entry};
use crate::theme;

/// A field named `id` for a number, led by `axis`'s letter and ended by `unit`; `placeholder`
/// shows while it is empty.
pub fn measurement_entry(
    ui: &mut Ui,
    id: Id,
    axis: Option<Axis>,
    placeholder: &str,
    unit: Option<&str>,
) -> EntryResponse {
    let t = theme::tokens(ui.ctx());
    let lead = axis.map(|axis| (axis_letter(axis), t.axis(axis)));
    kept_entry(ui, id, &InputLook { lead, unit, ..InputLook::number(placeholder) })
}

/// Puts `text` in the field named `id`, as if it had been typed.
pub fn set_entry_text(ctx: &Context, id: Id, text: &str) {
    ctx.data_mut(|d| d.insert_temp(entry_key(id), text.to_owned()));
}
