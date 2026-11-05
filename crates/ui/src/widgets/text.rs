//! Text and rules every screen uses: a muted line, a section's heading, an error line, bullets,
//! separators and a name cut to its room.

use egui::{Color32, FontId, Galley, Label, Painter, Rect, RichText, Sense, Stroke, Ui, Vec2};
use openspindle_present::{Severity, StatusLineVm};
use std::sync::Arc;

use super::lucide::paint_lucide;
use crate::theme::{self, Tokens, icon, line, space, stroke};

/// A muted line of text (at `size::XS`), wrapping.
pub fn muted(ui: &mut Ui, text: &str) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let rich = RichText::new(text).font(theme::regular(theme::size::XS)).color(t.muted_foreground);
    ui.add(Label::new(rich).wrap())
}

/// A muted paragraph on relaxed lines (`line::XS_RELAXED`): a dialog's or an
/// empty state's description.
pub fn muted_relaxed(ui: &mut Ui, text: &str) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let rich = RichText::new(text)
        .font(theme::regular(theme::size::XS))
        .color(t.muted_foreground)
        .line_height(Some(line::XS_RELAXED));
    ui.add(Label::new(rich).wrap())
}

/// A section's heading (medium, muted, at `size::XS`).
pub fn section_title(ui: &mut Ui, text: &str) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    ui.label(RichText::new(text).font(theme::medium(theme::size::XS)).color(t.muted_foreground))
}

/// A line saying what went wrong (in the destructive colour, at `size::XS`), wrapping.
pub fn error_text(ui: &mut Ui, text: &str) -> egui::Response {
    status_text(ui, &StatusLineVm::new(Severity::Error, text))
}

/// The colour a line of `severity` is written in: an error's, a warning's, muted for information
/// and success.
fn severity_colour(t: &Tokens, severity: Severity) -> Color32 {
    match severity {
        Severity::Error => t.destructive,
        Severity::Warning => t.warning,
        Severity::Info | Severity::Success => t.muted_foreground,
    }
}

/// A status line from its view model: its text (at `size::XS`, wrapping) in its severity's colour,
/// led by its icon when it has one.
pub fn status_text(ui: &mut Ui, vm: &StatusLineVm) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let colour = severity_colour(&t, vm.severity);
    let rich = RichText::new(&vm.text).font(theme::regular(theme::size::XS)).color(colour);
    let Some(lead) = vm.icon else {
        return ui.add(Label::new(rich).wrap());
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S1_5;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(icon::SM, line::XS), Sense::hover());
        let at = Rect::from_center_size(rect.center(), Vec2::splat(icon::SM));
        paint_lucide(ui.painter(), at, lead, colour);
        ui.add(Label::new(rich).wrap());
    })
    .response
}

/// Lines led by a bullet, muted, `space::S1` apart.
pub fn bullet_list<'a>(ui: &mut Ui, lines: impl IntoIterator<Item = &'a str>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        for text in lines {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::S2;
                muted(ui, "•");
                muted(ui, text);
            });
        }
    });
}

/// A horizontal rule across `ui` (`Separator`).
pub fn separator(ui: &mut Ui) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), stroke::BORDER), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, t.border);
    response
}

/// A vertical rule `height` tall (`Separator orientation="vertical"`), as toolbars put between
/// their groups.
pub fn separator_vertical(ui: &mut Ui, height: f32) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(stroke::BORDER, height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, t.border);
    response
}

/// A horizontal rule from `left` to `right` at `y`, over what is there (a rule to a frame's edges).
pub fn paint_rule(painter: &Painter, x: egui::Rangef, y: f32, colour: Color32) {
    painter.hline(x, y, Stroke::new(stroke::BORDER, colour));
}

/// `text` in `font`, cut with an ellipsis to fit `width`.
pub fn truncated(ui: &Ui, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// A control's label at `size::XS` in `colour`, its digits in the numeric face when `numeric`
/// (a select's), cut with an ellipsis to `width` when there is one.
pub fn control_label(ui: &Ui, text: &str, numeric: bool, colour: Color32, width: Option<f32>) -> Arc<Galley> {
    let mut job = match numeric {
        true => super::numeric::numeric_text(text, theme::size::XS, colour),
        false => {
            egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::regular(theme::size::XS), colour)
        }
    };
    job.wrap = match width {
        Some(width) => egui::text::TextWrapping::truncate_at_width(width.max(0.0)),
        None => egui::text::TextWrapping::no_max_width(),
    };
    ui.painter().layout_job(job)
}

/// Paints `galley` at `rect`'s start, centred on its height.
pub fn paint_text_start(painter: &Painter, rect: Rect, galley: Arc<Galley>, colour: Color32) {
    let at = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, colour);
}
