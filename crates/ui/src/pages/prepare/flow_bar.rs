//! An interactive flow's bar across the top of the Prepare view (I3): the flow's title and step,
//! and Cancel at its end, or Stop while the run is going. The page lays the view out below it.

use egui::{Align, Layout, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use openspindle_present::FlowBarVm;

use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, space, stroke};
use crate::widgets::{self, ButtonVariant, action_button};

/// The bar's height, its border included.
pub const HEIGHT: f32 = crate::theme::width::FLOW_BAR_HEIGHT;
/// Its content's inset from the view's sides.
const INSET: f32 = space::S4;

/// The bar in `rect`, the top of the view.
pub fn show(ui: &mut Ui, rect: Rect, vm: &FlowBarVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rect, 0.0, t.card);
    let border = Stroke::new(stroke::BORDER, t.border);
    ui.painter().hline(rect.x_range(), rect.bottom() - stroke::BORDER / 2.0, border);
    let inner = Rect::from_center_size(rect.center(), vec2(rect.width() - 2.0 * INSET, CONTROL_HEIGHT));
    // Cancel, or Stop, at the end; the header takes the room it leaves.
    let mut end = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    let variant = match vm.stop {
        true => ButtonVariant::Destructive,
        false => ButtonVariant::Outline,
    };
    action_button(&mut end, &vm.end, variant, out);
    let room = Rect::from_min_max(inner.min, pos2(end.min_rect().left() - space::S3, inner.max.y));
    let mut header =
        ui.new_child(UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)));
    widgets::card_header(&mut header, &vm.header, out);
}
