//! A badge: a pill `HEIGHT` high with its text in the medium face at `size::XXS`.

use egui::{Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use openspindle_present::IconId;

use super::lucide::{paint_lucide_with, paint_spinner};
use crate::theme::{self, Tokens, icon, space, stroke};

/// What leads a badge's text, `LEAD` wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BadgeLead {
    Icon(IconId),
    /// A `Spinner`, turning.
    Spinner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BadgeVariant {
    #[default]
    Default,
    Secondary,
    Destructive,
    /// The warning's colour, as Destructive has the danger's.
    Warning,
    Outline,
}

/// A badge's height.
const HEIGHT: f32 = space::S5;
/// A badge's padding at each side.
const PAD: f32 = space::S2;
/// The padding before a lead.
const PAD_LEAD: f32 = space::S1_5;
/// The gap between the lead and the text.
const LEAD_GAP: f32 = space::S1;
/// The lead's size.
const LEAD: f32 = icon::XS;
/// An outline badge's wash of the input fill (more in the dark theme), see-through so it reads
/// on any surface.
const INPUT_WASH: f32 = 0.2;
const INPUT_WASH_DARK: f32 = 0.3;

/// A count's height and its side padding: round for one digit.
const COUNT_HEIGHT: f32 = space::S4;
const COUNT_PAD: f32 = space::S1;

fn font() -> FontId {
    theme::medium(theme::size::XXS)
}

/// Its fill, border and text.
fn colours(t: &Tokens, variant: BadgeVariant) -> (Color32, Color32, Color32) {
    match variant {
        BadgeVariant::Default => (t.primary, Color32::TRANSPARENT, t.primary_foreground),
        BadgeVariant::Secondary => (t.secondary, Color32::TRANSPARENT, t.secondary_foreground),
        BadgeVariant::Destructive => (t.tint(t.destructive), Color32::TRANSPARENT, t.destructive),
        BadgeVariant::Warning => (t.tint(t.warning), Color32::TRANSPARENT, t.warning),
        BadgeVariant::Outline => {
            let wash = match t.dark {
                true => INPUT_WASH_DARK,
                false => INPUT_WASH,
            };
            (t.input.gamma_multiply(wash), t.border, t.foreground)
        }
    }
}

/// The width of `text` in a badge's font.
fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font(), Color32::PLACEHOLDER).size().x
}

/// The size of a badge showing `text`, led or not.
fn size_of(ui: &Ui, text: &str, lead: bool) -> Vec2 {
    let start = match lead {
        true => PAD_LEAD + LEAD + LEAD_GAP,
        false => PAD,
    };
    Vec2::new(start + text_width(ui, text) + PAD, HEIGHT)
}

/// Paints a badge into `rect`: its pill, its lead and its text after it.
fn paint(ui: &Ui, rect: Rect, text: &str, variant: BadgeVariant, lead: Option<BadgeLead>) {
    let t = theme::tokens(ui.ctx());
    let (fill, border, colour) = colours(&t, variant);
    let painter = ui.painter();
    painter.rect(rect, rect.height() / 2.0, fill, Stroke::new(stroke::BORDER, border), StrokeKind::Inside);
    let galley = painter.layout_no_wrap(text.to_owned(), font(), colour);
    let Some(lead) = lead else {
        painter.galley(rect.center() - galley.size() / 2.0, galley, colour);
        return;
    };
    let at = Rect::from_min_size(
        egui::pos2(rect.left() + PAD_LEAD, rect.center().y - LEAD / 2.0),
        Vec2::splat(LEAD),
    );
    match lead {
        BadgeLead::Icon(id) => paint_lucide_with(painter, at, id, colour, icon::STROKE_BOLD, 0.0),
        BadgeLead::Spinner => paint_spinner(ui, at, colour),
    }
    let text_at = egui::pos2(at.right() + LEAD_GAP, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_at, galley, colour);
}

pub fn badge(ui: &mut Ui, text: &str, variant: BadgeVariant) -> Response {
    badge_with(ui, text, variant, None)
}

/// The size of a badge showing `text` (no lead).
pub fn badge_size(ui: &Ui, text: &str) -> Vec2 {
    size_of(ui, text, false)
}

/// Paints a badge showing `text` into `rect` (as [`badge_size`] gives).
pub fn paint_badge(ui: &Ui, rect: Rect, text: &str, variant: BadgeVariant) {
    paint(ui, rect, text, variant, None);
}

/// A badge with `lead` before its text.
pub fn badge_with(ui: &mut Ui, text: &str, variant: BadgeVariant, lead: Option<BadgeLead>) -> Response {
    let (rect, response) = ui.allocate_exact_size(size_of(ui, text, lead.is_some()), Sense::hover());
    paint(ui, rect, text, variant, lead);
    response
}

/// The size of a count showing `text` over a button's corner: `COUNT_HEIGHT` high, round for one digit.
pub fn count_size(ui: &Ui, text: &str) -> Vec2 {
    Vec2::new((text_width(ui, text) + 2.0 * COUNT_PAD).max(COUNT_HEIGHT), COUNT_HEIGHT)
}

/// Paints a count into `rect` (as [`count_size`] gives): a solid pill with white text, amber for
/// a warning and the danger's colour for an error, standing off what it overlaps by its shadow,
/// whatever is behind it.
pub fn paint_count(ui: &Ui, rect: Rect, text: &str, variant: BadgeVariant) {
    let t = theme::tokens(ui.ctx());
    let fill = match variant {
        BadgeVariant::Warning => t.amber,
        BadgeVariant::Destructive => t.destructive,
        BadgeVariant::Default | BadgeVariant::Secondary | BadgeVariant::Outline => t.primary,
    };
    let text_colour = match variant {
        BadgeVariant::Warning => t.warning_foreground,
        BadgeVariant::Destructive => t.destructive_foreground,
        BadgeVariant::Default | BadgeVariant::Secondary | BadgeVariant::Outline => t.primary_foreground,
    };
    let radius = rect.height() / 2.0;
    ui.painter().add(t.shadow_md.as_shape(rect, radius));
    ui.painter().rect_filled(rect, radius, fill);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font(), text_colour);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, text_colour);
}
