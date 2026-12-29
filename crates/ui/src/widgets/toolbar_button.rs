//! An icon-only ghost button (which can be pressed, as a toggle), with a tooltip naming it.

use egui::{Id, RectAlign, Response, RichText, Role, Sense, Ui, Vec2, WidgetInfo};

use openspindle_present::IconId;

use super::button::{ButtonLead, ButtonVariant, paint_button_frame};
use super::lucide::{paint_lucide, paint_spinner};
use super::tooltip;
use crate::theme::{self, ControlSize, icon};

/// An icon button with the id `id`; `pressed` shows it on (the muted fill). Its tooltip names it
/// `label`, beside it in a vertical layout and below it otherwise.
pub fn toolbar_button(ui: &mut Ui, id: Id, icon: IconId, label: &str, pressed: bool) -> Response {
    toolbar_button_sized(ui, id, icon, label, pressed, ControlSize::Default)
}

/// [`toolbar_button`] showing `lead`: its icon, or a spinner while what it asks for is under way.
pub fn toolbar_button_lead(
    ui: &mut Ui,
    id: Id,
    lead: ButtonLead,
    label: &str,
    pressed: bool,
    size: ControlSize,
) -> Response {
    let response = paint(ui, id, lead, label, pressed, size);
    let align = match ui.layout().is_vertical() {
        true => RectAlign::RIGHT,
        false => RectAlign::BOTTOM,
    };
    tooltip(response, label, align)
}

/// [`toolbar_button`] at `size` (the Prepare toolbar's is larger), its icon the size's
/// (at least `icon::MD`).
pub fn toolbar_button_sized(
    ui: &mut Ui,
    id: Id,
    icon_id: IconId,
    label: &str,
    pressed: bool,
    size: ControlSize,
) -> Response {
    let response = paint(ui, id, ButtonLead::Icon(icon_id), label, pressed, size);
    let align = match ui.layout().is_vertical() {
        true => RectAlign::RIGHT,
        false => RectAlign::BOTTOM,
    };
    tooltip(response, label, align)
}

/// [`toolbar_button_sized`] whose tooltip, below it, is its `title` over `text`: what it does or
/// why it is unavailable (the title medium).
pub fn toolbar_button_titled(
    ui: &mut Ui,
    id: Id,
    icon: IconId,
    (title, text): (&str, &str),
    pressed: bool,
    size: theme::ControlSize,
) -> Response {
    let response = paint(ui, id, ButtonLead::Icon(icon), title, pressed, size);
    let align = match ui.layout().is_vertical() {
        true => RectAlign::RIGHT,
        false => RectAlign::BOTTOM,
    };
    let mut tip = match response.enabled() {
        true => egui::Tooltip::for_enabled(&response),
        false => egui::Tooltip::for_disabled(&response),
    };
    let ctx = response.ctx.clone();
    let t = theme::tokens(&ctx);
    tip.popup = tip
        .popup
        .frame(super::tooltip_frame(&ctx))
        .align(align)
        .align_alternatives(&[])
        .gap(theme::space::S2);
    tip.show(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::S0_5;
        ui.label(RichText::new(title).font(theme::medium(theme::size::XS)).color(t.background));
        super::tip_text(ui, text);
    });
    response
}

/// The button: muted while pressed, the ghost hover while hovered, its icon nudged down
/// while pressed.
fn paint(
    ui: &mut Ui,
    id: Id,
    lead: ButtonLead,
    label: &str,
    pressed: bool,
    size: theme::ControlSize,
) -> Response {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size.height()), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, pressed, label));
    // The ghost button's hover and its pressed nudge; pressed, the muted fill over it.
    let nudge = paint_button_frame(ui, &response, ButtonVariant::Ghost, rect, size);
    if pressed {
        ui.painter().rect_filled(rect, t.radius.md, t.muted);
    }
    let icon_rect =
        egui::Rect::from_center_size(rect.center() + nudge, Vec2::splat(size.icon().max(icon::MD)));
    match lead {
        ButtonLead::Icon(icon) => paint_lucide(ui.painter(), icon_rect, icon, t.foreground),
        ButtonLead::Spinner => paint_spinner(ui, icon_rect, t.foreground),
    }
    response
}
