//! The rows of an NC program's listing, drawn the same wherever it is shown (the Job page's
//! G-code and the NC Source dialog): a section header, a line's number and its code, at one
//! height and with one set of columns.

use egui::{Align2, Color32, Pos2, Rect, Ui, Vec2, pos2};
use openspindle_present::ListingHeaderVm;

use crate::theme::{self, icon, line, space};
use crate::widgets::{numeric_text, paint_lucide};

/// A row's height; headers and lines share it, so the listing scrolls by rows.
pub const ROW: f32 = line::ROW;
/// The row's columns: the padding, the line number, the change mark and the gaps between.
pub const PAD: f32 = space::S2;
pub const NUMBER: f32 = theme::width::LINE_NUMBER;
pub const MARK: f32 = space::S4;
pub const GAP: f32 = space::S2;
/// Where a line's code starts from the row's left edge.
pub const CODE_X: f32 = PAD + NUMBER + GAP + MARK + GAP;

/// A section header over `rect`: the section's icon and its name on the muted band.
pub fn listing_header(ui: &Ui, rect: Rect, header: &ListingHeaderVm) {
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, t.muted);
    let mark = Rect::from_center_size(
        pos2(rect.left() + PAD + icon::SM / 2.0, rect.center().y),
        Vec2::splat(icon::SM),
    );
    paint_lucide(ui.painter(), mark, header.icon, t.foreground);
    let font = match header.code {
        true => theme::mono(theme::size::XS),
        false => theme::regular(theme::size::XS),
    };
    ui.painter().text(
        pos2(mark.right() + GAP, rect.center().y),
        Align2::LEFT_CENTER,
        &header.label,
        font,
        t.foreground,
    );
}

/// A line's number, right-aligned in its column of the row at `rect`.
pub fn line_number(ui: &Ui, rect: Rect, line: u32) {
    let t = theme::tokens(ui.ctx());
    let number = numeric_text(&line.to_string(), theme::size::XS, t.muted_foreground);
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(number));
    let at = pos2(rect.left() + PAD + NUMBER - galley.size().x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, t.muted_foreground);
}

/// A line's code, at the code column of the row at `rect`.
pub fn line_code(ui: &Ui, rect: Rect, code: &str, colour: Color32) {
    ui.painter().text(
        Pos2::new(rect.left() + CODE_X, rect.center().y),
        Align2::LEFT_CENTER,
        code,
        theme::mono(theme::size::XS),
        colour,
    );
}
