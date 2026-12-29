//! A popover (`width::POPOVER` wide, on the popover fill with a shadow and a faint ring), under
//! the control that opens it, centred.

use egui::{Frame, Popup, PopupCloseBehavior, PopupKind, RectAlign, Response, RichText, Ui};

use super::card::{frame_room, surface};
use crate::theme::{self, Tokens, space};

/// Its padding at each side: what it takes of its width around its contents.
pub const POPOVER_PADDING: f32 = space::S2_5;

/// A popover's frame.
pub fn popover_frame(t: &Tokens) -> Frame {
    surface(t, t.popover, POPOVER_PADDING).shadow(t.shadow_md)
}

/// A popover anchored to `trigger`: a click on it opens and closes it, as do Escape and a click
/// elsewhere. `width` is the popover's outer width ([`crate::theme::width::POPOVER`] unless the caller
/// sets another). Returns what `add_contents` returned while it is open.
pub fn popover<R>(trigger: &Response, width: f32, add_contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    popover_aligned(trigger, width, RectAlign::BOTTOM, RectAlign::TOP, space::S1, add_contents)
}

/// [`popover`] on the side `align` puts it (`alternative` when that does not fit), `gap` points
/// from `trigger`.
pub fn popover_aligned<R>(
    trigger: &Response,
    width: f32,
    align: RectAlign,
    alternative: RectAlign,
    gap: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let t = theme::tokens(&trigger.ctx);
    let frame = popover_frame(&t);
    let inner = width - frame_room(&frame).x;
    Popup::from_toggle_button_response(trigger)
        .kind(PopupKind::Popup)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(align)
        .align_alternatives(&[alternative])
        .gap(gap)
        .frame(frame)
        .width(width)
        .show(|ui| {
            ui.set_width(inner);
            // `space::S4` between the items.
            ui.spacing_mut().item_spacing.y = space::S4;
            add_contents(ui)
        })
        .map(|inner| inner.inner)
}

/// A popover's title (medium, at `size::SM`).
pub fn popover_title(ui: &mut Ui, text: &str) -> Response {
    let t = theme::tokens(ui.ctx());
    ui.label(RichText::new(text).font(theme::medium(theme::size::SM)).color(t.popover_foreground))
}
