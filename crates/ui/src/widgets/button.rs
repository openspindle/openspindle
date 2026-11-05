//! Buttons (medium at `size::XS`, at the sizes of [`ButtonSize`]): a text button led by an icon
//! or a spinner, and a square icon button. A disabled `Ui` fades them (egui's `disabled_alpha`).

use egui::{Color32, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use openspindle_present::IconId;

use super::lucide::{paint_lucide_with, paint_spinner};
use crate::theme::{self, ControlSize, Tokens, space, stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonVariant {
    #[default]
    Default,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    /// The warning colour as fill (an alert's fix).
    Warning,
    /// Primary text, underlined while hovered, no fill (a fix that only navigates).
    Link,
    /// Stop: the destructive look, its lead drawn as a filled square.
    Stop,
}

/// How an icon button sits on what it is drawn over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonLook {
    /// The variant's own look.
    #[default]
    Plain,
    /// Translucent secondary over a picture (`OVERLAY_FILL` of the secondary fill), with the
    /// usual radius (a camera feed's corner).
    Overlay,
    /// [`ButtonLook::Overlay`] as a round button of `OVERLAY_ROUND` with a larger icon (the feed's middle).
    OverlayRound,
}

/// A round overlay button's diameter.
pub const OVERLAY_ROUND: f32 = 40.0;
/// How much of the secondary fill an overlay button shows over the picture.
const OVERLAY_FILL: f32 = 0.7;

/// A button's size: `Xs`, `Sm`, default, `Lg`.
pub type ButtonSize = ControlSize;

/// What a variant paints: its fill at rest and hovered, its border and its text.
struct Paint {
    fill: Color32,
    hover: Color32,
    border: Color32,
    text: Color32,
}

fn paint_of(t: &Tokens, variant: ButtonVariant) -> Paint {
    let none = Color32::TRANSPARENT;
    match variant {
        ButtonVariant::Default => Paint {
            fill: t.primary,
            hover: t.primary.gamma_multiply(0.8),
            border: none,
            text: t.primary_foreground,
        },
        ButtonVariant::Outline => {
            // The input's wash: more of it in the dark theme, and more again while hovered.
            let fill = match t.dark {
                true => t.input.gamma_multiply(0.3),
                false => none,
            };
            Paint { fill, hover: t.input.gamma_multiply(0.5), border: t.border, text: t.foreground }
        }
        ButtonVariant::Secondary => Paint {
            fill: t.secondary,
            hover: t.secondary_hover(),
            border: none,
            text: t.secondary_foreground,
        },
        ButtonVariant::Ghost => {
            Paint { fill: none, hover: t.ghost_hover(), border: none, text: t.foreground }
        }
        ButtonVariant::Destructive | ButtonVariant::Stop => {
            // A faint destructive wash that deepens while hovered, deeper again in the dark theme.
            let (fill, hover) = match t.dark {
                true => (t.destructive.gamma_multiply(0.2), t.destructive.gamma_multiply(0.3)),
                false => (t.destructive.gamma_multiply(0.1), t.destructive.gamma_multiply(0.2)),
            };
            Paint { fill, hover, border: none, text: t.destructive }
        }
        ButtonVariant::Warning => {
            let (fill, hover) = match t.dark {
                true => (t.warning.gamma_multiply(0.75), t.warning.gamma_multiply(0.6)),
                false => (t.warning, t.warning.gamma_multiply(0.8)),
            };
            Paint { fill, hover, border: none, text: t.warning_foreground }
        }
        ButtonVariant::Link => Paint { fill: none, hover: none, border: none, text: t.primary },
    }
}

/// A text button at the default size.
pub fn button(ui: &mut Ui, text: &str, variant: ButtonVariant) -> Response {
    button_lead(ui, text, None, variant, ButtonSize::Default, 0.0)
}

/// A button at `size`, with a leading `icon` when there is one.
pub fn button_with(
    ui: &mut Ui,
    text: &str,
    icon: Option<IconId>,
    variant: ButtonVariant,
    size: ButtonSize,
) -> Response {
    button_lead(ui, text, icon.map(ButtonLead::Icon), variant, size, 0.0)
}

/// What leads a button's label: an icon, or a spinner while its
/// request is in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonLead {
    Icon(IconId),
    Spinner,
}

/// How wide a button with `text` is at `size` (led by an icon or a spinner when `lead`), for a
/// row that gives the rest of its width to a field beside it.
pub fn button_width(ui: &Ui, text: &str, lead: bool, size: ButtonSize) -> f32 {
    let galley =
        ui.painter().layout_no_wrap(text.to_owned(), theme::medium(size.text()), Color32::PLACEHOLDER);
    lead_width(lead, size) + galley.size().x + size.pad()
}

fn lead_width(lead: bool, size: ButtonSize) -> f32 {
    match lead {
        // `space::S1` between the icon and the text.
        true => size.pad_icon() + size.icon() + space::S1,
        false => size.pad(),
    }
}

/// [`button_sized`] led by an icon or a spinner.
pub fn button_lead(
    ui: &mut Ui,
    text: &str,
    lead_with: Option<ButtonLead>,
    variant: ButtonVariant,
    size: ButtonSize,
    width: f32,
) -> Response {
    let t = theme::tokens(ui.ctx());
    let p = paint_of(&t, variant);
    let enabled = ui.is_enabled();
    let galley =
        ui.painter().layout_no_wrap(text.to_owned(), theme::medium(size.text()), Color32::PLACEHOLDER);
    let lead = lead_width(lead_with.is_some(), size);
    let natural = lead + galley.size().x + size.pad();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(natural.max(width), size.height()), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let nudge = paint_button_frame(ui, &response, variant, rect, size);
    // The content's start, centred in a button wider than it.
    let left = rect.left() + (rect.width() - natural) / 2.0;
    let at = Rect::from_center_size(
        egui::pos2(left + size.pad_icon() + size.icon() / 2.0, rect.center().y) + nudge,
        Vec2::splat(size.icon()),
    );
    match lead_with {
        Some(ButtonLead::Icon(_)) if variant == ButtonVariant::Stop => paint_stop_square(ui, at, p.text),
        Some(ButtonLead::Icon(icon)) => {
            paint_lucide_with(ui.painter(), at, icon, p.text, size.icon_stroke(), 0.0)
        }
        Some(ButtonLead::Spinner) => paint_spinner(ui, at, p.text),
        None => {}
    }
    let at = egui::pos2(left + lead, rect.center().y - galley.size().y / 2.0) + nudge;
    if variant == ButtonVariant::Link && response.hovered() {
        let y = at.y + galley.size().y + stroke::BORDER;
        ui.painter().hline(at.x..=at.x + galley.size().x, y, Stroke::new(stroke::BORDER, p.text));
    }
    ui.painter().galley(at, galley, p.text);
    response
}

/// lucide's square filled in `colour` at `at`: x, y 3-21 of 24 with rx 2, stroked 2 wide, so filled
/// it spans 2-22.
fn paint_stop_square(ui: &Ui, at: Rect, colour: Color32) {
    let view = theme::icon::VIEW_BOX;
    let square = Rect::from_center_size(
        at.center(),
        Vec2::splat(at.width() * (view - 2.0 * theme::icon::STROKE) / view),
    );
    let radius = at.width() * (theme::icon::STROKE + 1.0) / view;
    ui.painter().rect_filled(square, radius, colour);
}

/// An icon-only button over a picture, in `look` (an overlay): `lead`, `label` naming it for
/// assistive technology, at `size` unless the look is round. Its tooltip is the caller's.
pub fn icon_button_look(
    ui: &mut Ui,
    lead: ButtonLead,
    label: &str,
    variant: ButtonVariant,
    look: ButtonLook,
    size: ButtonSize,
) -> Response {
    if look == ButtonLook::Plain {
        return icon_button_lead(ui, lead, label, variant, size);
    }
    let t = theme::tokens(ui.ctx());
    let enabled = ui.is_enabled();
    let round = look == ButtonLook::OverlayRound;
    let side = match round {
        true => OVERLAY_ROUND,
        false => size.height(),
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let fill = match response.hovered() {
        true => t.secondary_hover(),
        false => t.secondary.gamma_multiply(OVERLAY_FILL),
    };
    let radius = match round {
        true => rect.height() / 2.0,
        false => f32::from(t.radius.md),
    };
    ui.painter().rect_filled(rect, radius, fill);
    let (icon_side, icon_stroke) = match round {
        true => (theme::icon::XL, ButtonSize::Lg.icon_stroke()),
        false => (size.icon(), size.icon_stroke()),
    };
    let at = Rect::from_center_size(rect.center(), Vec2::splat(icon_side));
    match lead {
        ButtonLead::Icon(icon) => {
            paint_lucide_with(ui.painter(), at, icon, t.secondary_foreground, icon_stroke, 0.0)
        }
        ButtonLead::Spinner => paint_spinner(ui, at, t.secondary_foreground),
    }
    response
}

/// A square icon-only button (as large as `size` makes a control: Default, Xs, Sm or Lg);
/// `label` names it for assistive technology. Its tooltip is the caller's.
pub fn icon_button(
    ui: &mut Ui,
    icon: IconId,
    label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
) -> Response {
    icon_button_lead(ui, ButtonLead::Icon(icon), label, variant, size)
}

/// [`icon_button`] showing `lead`: its icon, or a spinner while what it asks for is under way.
pub fn icon_button_lead(
    ui: &mut Ui,
    lead: ButtonLead,
    label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
) -> Response {
    let t = theme::tokens(ui.ctx());
    let p = paint_of(&t, variant);
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size.height()), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let nudge = paint_button_frame(ui, &response, variant, rect, size);
    let at = Rect::from_center_size(rect.center() + nudge, Vec2::splat(size.icon()));
    match lead {
        ButtonLead::Icon(icon) => paint_lucide_with(ui.painter(), at, icon, p.text, size.icon_stroke(), 0.0),
        ButtonLead::Spinner => paint_spinner(ui, at, p.text),
    }
    response
}

/// The radius of a button at `size`: the small radius for `Xs`, else the medium.
fn radius_of(t: &Tokens, size: ButtonSize) -> u8 {
    match size {
        ButtonSize::Xs => t.radius.sm,
        _ => t.radius.md,
    }
}

/// Paints a button's fill and border into `rect` for `response` (hovered, pressed); returns the
/// pressed nudge, for what is drawn on it. For controls that paint
/// their own content on a button's frame (a jog pad, a camera feed's button).
pub fn paint_button_frame(
    ui: &Ui,
    response: &Response,
    variant: ButtonVariant,
    rect: Rect,
    size: ButtonSize,
) -> Vec2 {
    let t = theme::tokens(ui.ctx());
    let p = paint_of(&t, variant);
    let fill = match response.hovered() {
        true => p.hover,
        false => p.fill,
    };
    let radius = radius_of(&t, size);
    ui.painter().rect(rect, radius, fill, Stroke::new(stroke::BORDER, p.border), StrokeKind::Inside);
    match response.is_pointer_button_down_on() {
        true => Vec2::new(0.0, stroke::BORDER),
        false => Vec2::ZERO,
    }
}
