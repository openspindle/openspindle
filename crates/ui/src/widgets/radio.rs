//! A radio (round, with a dot when picked), the one every radio is
//! drawn with: a visibility choice, an import choice's card, a radio list's row.

use egui::{Pos2, Stroke, Ui};

use crate::theme::{self, icon, over, space, stroke};

/// The radio's diameter.
pub const RADIO: f32 = icon::LG;
/// Its dot.
const DOT: f32 = space::S2;
/// An unpicked radio's fill in the dark theme: this share of the input fill.
const FILL_DARK: f32 = 0.3;

/// A radio centred on `centre`, picked when `picked`: the primary disc and a dot, or an outlined
/// circle.
pub fn paint_radio(ui: &Ui, centre: Pos2, picked: bool) {
    let t = theme::tokens(ui.ctx());
    let painter = ui.painter();
    match picked {
        true => {
            painter.circle(centre, RADIO / 2.0, t.primary, Stroke::new(stroke::BORDER, t.primary));
            painter.circle_filled(centre, DOT / 2.0, t.primary_foreground);
        }
        false => {
            let inside = match t.dark {
                true => over(t.popover, t.input, FILL_DARK),
                false => t.popover,
            };
            let radius = (RADIO - stroke::BORDER) / 2.0;
            painter.circle(centre, radius, inside, Stroke::new(stroke::BORDER, t.input));
        }
    }
}
