//! Requests from other clients waiting for the user's approval: a floating card at the top right
//! under the header. Never modal: the window, and Stop, keep working behind it. Approve answers
//! only a pointer click: it takes no shortcut and no default focus, and Enter never approves.

use egui::{Align2, Area, Context, Id, Order, PointerButton, RectAlign, RichText, Vec2};
use openspindle_present::{ApprovalVm, ApprovalsVm, HeaderVm};

use super::dialogs::footer_row;
use super::header::HEIGHT;
use super::{FLOATING_GAP, FLOATING_INSET};
use crate::widgets::{self, ButtonVariant, action_button, reading, reason_tooltip};
use crate::{Intents, ids, theme};

/// The card's width.
pub const WIDTH: f32 = theme::width::APPROVALS;
/// How long a request shows before Approve takes a click, seconds.
pub const READ_TIME: f64 = ApprovalsVm::READ_TIME;

/// The card for the oldest request, while `open`. Approve takes only a press that began at
/// `armed_at` (egui's input time) or later.
pub fn show(ctx: &Context, vm: &ApprovalsVm, open: bool, armed_at: f64, out: &mut Intents) {
    let (true, Some(request)) = (open, &vm.current) else { return };
    // When the last primary press began: the click that ends it counts only if it began armed.
    let press_id = Id::unique(ids::APPROVALS).with("press");
    let (now, pressed) = ctx.input(|i| (i.time, i.pointer.primary_pressed()));
    if pressed {
        ctx.data_mut(|d| d.insert_temp(press_id, now));
    }
    let pressed_at = ctx.data(|d| d.get_temp::<f64>(press_id)).unwrap_or(f64::NEG_INFINITY);
    if now < armed_at {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(armed_at - now));
    }
    let arming = Arming { armed: now >= armed_at, pressed_after: pressed_at >= armed_at };
    let area = Area::new(Id::unique(ids::APPROVALS))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_TOP, Vec2::new(-FLOATING_INSET, HEIGHT + FLOATING_GAP));
    widgets::overlay_card(ctx, area, widgets::CardSize::Default, Some(WIDTH), |ui| {
        card(ui, request, arming, out)
    });
}

/// Whether Approve takes clicks yet, and whether the press under way began once it did.
#[derive(Debug, Clone, Copy)]
struct Arming {
    armed: bool,
    pressed_after: bool,
}

fn card(ui: &mut egui::Ui, vm: &ApprovalVm, arming: Arming, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    widgets::muted(ui, &vm.client);
    widgets::card_header(ui, &HeaderVm::new(vm.title.as_str()), out);
    for detail in &vm.details {
        reading(ui, detail);
    }
    if let Some(warning) = &vm.warning {
        let text = RichText::new(warning).font(theme::regular(theme::size::XS)).color(t.warning);
        ui.add(egui::Label::new(text).wrap());
    }
    ui.label(widgets::numeric_text(&vm.age, theme::size::XS, t.muted_foreground));
    footer_row(
        ui,
        |_| {},
        |ui| {
            approve(ui, vm, arming, out);
            action_button(ui, &vm.deny, ButtonVariant::Outline, out);
        },
    );
}

/// Approve: a pointer click only (a focused button's Enter or Space is not an approval), from a
/// press that began once the request had shown for [`READ_TIME`].
fn approve(ui: &mut egui::Ui, vm: &ApprovalVm, arming: Arming, out: &mut Intents) {
    let action = &vm.approve_when(arming.armed);
    let enabled = action.enabled();
    let response =
        ui.add_enabled_ui(enabled, |ui| widgets::button(ui, action.label(), ButtonVariant::Default)).inner;
    if response.has_focus() {
        response.surrender_focus();
    }
    if enabled && arming.pressed_after && response.clicked_by(PointerButton::Primary) {
        out.extend(action.commands().cloned());
    }
    reason_tooltip(response, action, RectAlign::TOP);
}
