//! A label that explains itself: with a hint, its
//! text is underlined in dots (the muted colour, faint) and resting the pointer on it for 300 ms
//! shows the hint above it, in the tooltip with its arrow. Without one, the label alone.

use egui::{Color32, FontId, Id, Pos2, RectAlign, Response, RichText, Sense, Shape, Stroke, Ui};

use super::{tip_text, tooltip_frame};
use crate::theme::{self, duration, space, stroke};

/// How long the pointer rests before the hint shows (`delay={300}`).
const DELAY: f64 = duration::HINT;

/// Where the hover start times live in the context's data; salted with the label's id.
const HOVER: &str = "widgets.hint.hover";

/// The underline's colour against the muted text colour.
const DECORATION: f32 = 0.4;

/// The arrow (a square turned 45 degrees, half out of the tip's edge): its width across the edge, twice
/// how far it reaches out.
const ARROW: f32 = space::S2_5;

/// `text` in `font` and `colour`, explained by `hint` when there is one.
pub fn hint_label(ui: &mut Ui, text: &str, font: FontId, colour: Color32, hint: Option<&str>) -> Response {
    let Some(hint) = hint else {
        return ui.label(RichText::new(text).font(font).color(colour));
    };
    let t = theme::tokens(ui.ctx());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, colour);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    // The baseline, then underline-offset-4.
    let baseline = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|g| row.pos.y + g.pos.y))
        .unwrap_or(galley.size().y);
    let y = rect.top() + baseline + space::S1;
    ui.painter().galley(rect.min, galley, colour);
    // Dots a stroke long, a stroke apart.
    let dot = Stroke::new(stroke::BORDER, t.muted_foreground.gamma_multiply(DECORATION));
    let mut x = rect.left() + stroke::BORDER / 2.0;
    while x < rect.right() {
        ui.painter().line_segment([Pos2::new(x, y), Pos2::new(x + stroke::BORDER, y)], dot);
        x += 2.0 * stroke::BORDER;
    }
    hint_tooltip(response, hint, RectAlign::TOP)
}

/// Shows `text` beside `response` after the pointer has rested on it for 300 ms, on the side
/// `align` gives, in the tooltip (wrapping at `width::POPOVER`) with its arrow pointing at the control.
pub fn hint_tooltip(response: Response, text: &str, align: RectAlign) -> Response {
    let ctx = response.ctx.clone();
    let key = Id::unique(HOVER).with(response.id);
    if !response.hovered() {
        ctx.data_mut(|d| d.remove::<f64>(key));
        return response;
    }
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    if now - since < DELAY {
        ctx.request_repaint_after_secs((DELAY - (now - since)) as f32);
        return response;
    }
    let t = theme::tokens(&ctx);
    let mut tip = egui::Tooltip::for_enabled(&response);
    tip.popup = tip.popup.frame(tooltip_frame(&ctx)).align(align).align_alternatives(&[]).gap(space::S1);
    let shown = tip.show(|ui| tip_text(ui, text));
    if let Some(shown) = shown {
        arrow(&ctx, shown.response.layer_id, shown.response.rect, response.rect, t.foreground);
    }
    response
}

/// The tooltip's arrow ([`ARROW`]): a triangle on the side of `tip` facing `anchor`, kept off
/// its rounded corners.
fn arrow(ctx: &egui::Context, layer: egui::LayerId, tip: egui::Rect, anchor: egui::Rect, colour: Color32) {
    if let Some(points) = arrow_points(tip, anchor) {
        ctx.layer_painter(layer).add(Shape::convex_polygon(points.to_vec(), colour, Stroke::NONE));
    }
}

fn arrow_points(tip: egui::Rect, anchor: egui::Rect) -> Option<[Pos2; 3]> {
    const HALF: f32 = ARROW / 2.0;
    const DEPTH: f32 = ARROW / 2.0;
    let inset = space::S2;
    let x = anchor.center().x.clamp(tip.left() + inset, tip.right() - inset);
    let y = anchor.center().y.clamp(tip.top() + inset, tip.bottom() - inset);
    if tip.bottom() <= anchor.top() {
        let b = tip.bottom();
        return Some([Pos2::new(x - HALF, b), Pos2::new(x + HALF, b), Pos2::new(x, b + DEPTH)]);
    }
    if tip.top() >= anchor.bottom() {
        let top = tip.top();
        return Some([Pos2::new(x - HALF, top), Pos2::new(x, top - DEPTH), Pos2::new(x + HALF, top)]);
    }
    if tip.right() <= anchor.left() {
        let r = tip.right();
        return Some([Pos2::new(r, y - HALF), Pos2::new(r + DEPTH, y), Pos2::new(r, y + HALF)]);
    }
    if tip.left() >= anchor.right() {
        let l = tip.left();
        return Some([Pos2::new(l, y - HALF), Pos2::new(l, y + HALF), Pos2::new(l - DEPTH, y)]);
    }
    None
}
