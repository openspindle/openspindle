//! An alert (a bordered card), its icon beside a title (medium) and a muted description, and an
//! action at its top right, the text kept clear of it.

use std::cell::RefCell;

use egui::{
    Align, Color32, Frame, InnerResponse, Label, Layout, Rect, Response, RichText, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};
use openspindle_present::{AlertVariantVm, AlertVm, IconId};

use super::alert_list::alert_bullets;
use super::button::{ButtonSize, ButtonVariant};
use super::lucide::{paint_lucide, paint_spinner};
use crate::Intents;
use crate::theme::{self, Tokens, icon, line, space, stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlertVariant {
    #[default]
    Default,
    /// In the destructive colour, its description at 90 %.
    Destructive,
    /// In the warning colour, its description at 90 %.
    Warning,
}

/// The variant a view model's alert draws in.
pub fn alert_variant(vm: AlertVariantVm) -> AlertVariant {
    match vm {
        AlertVariantVm::Default => AlertVariant::Default,
        AlertVariantVm::Destructive => AlertVariant::Destructive,
        AlertVariantVm::Warning => AlertVariant::Warning,
    }
}

/// An alert from its view model: its icon (a spinner while `pending`), title, description,
/// paragraphs and bullets, its action (an extra-small button) at its top right and
/// its actions under the text. Its buttons follow its variant: a warning's are warning buttons,
/// the others outline.
pub fn alert_vm(ui: &mut Ui, vm: &AlertVm, out: &mut Intents) -> Response {
    let variant = alert_variant(vm.variant);
    let button = match variant {
        AlertVariant::Warning => ButtonVariant::Warning,
        AlertVariant::Default | AlertVariant::Destructive => ButtonVariant::Outline,
    };
    let lead = match (vm.pending, vm.icon) {
        (true, _) => Some(Lead::Spinner),
        (false, icon) => icon.map(Lead::Icon),
    };
    // The corner and the body are drawn one after the other, both pushing to `out`.
    let out = RefCell::new(out);
    let corner = |ui: &mut Ui| {
        if let Some(action) = &vm.action {
            super::action::action_button_sized(
                ui,
                action,
                button,
                ButtonSize::Xs,
                0.0,
                &mut out.borrow_mut(),
            );
        }
    };
    let body = |ui: &mut Ui| {
        describe(ui, variant, vm.description.as_deref());
        for paragraph in &vm.body {
            describe(ui, variant, Some(paragraph));
        }
        if !vm.bullets.is_empty() {
            alert_bullets(ui, variant, vm.bullets.iter().map(String::as_str));
        }
        if vm.actions.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S2;
            for action in &vm.actions {
                super::action::action_button_sized(
                    ui,
                    action,
                    button,
                    ButtonSize::Xs,
                    0.0,
                    &mut out.borrow_mut(),
                );
            }
        });
    };
    framed(ui, variant, lead, vm.title.as_deref(), corner, body).0.response
}

/// What leads an alert's title: its icon, or a spinner while what it reports is in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lead {
    Icon(IconId),
    Spinner,
}

/// The least room kept clear of an action at the alert's right, from its border; a
/// wider action keeps its own width and a `space::S2` clear.
const ACTION_ROOM: f32 = 72.0;

/// A tinted alert's description against its title.
const DESCRIPTION: f32 = 0.9;

/// Its title (and icon) colour and its description colour.
pub fn alert_colours(t: &Tokens, variant: AlertVariant) -> (Color32, Color32) {
    match variant {
        AlertVariant::Default => (t.card_foreground, t.muted_foreground),
        AlertVariant::Destructive => (t.destructive, t.destructive.gamma_multiply(DESCRIPTION)),
        AlertVariant::Warning => (t.warning, t.warning.gamma_multiply(DESCRIPTION)),
    }
}

/// An alert the width of the row.
pub fn alert(
    ui: &mut Ui,
    variant: AlertVariant,
    icon: Option<IconId>,
    title: Option<&str>,
    description: Option<&str>,
) -> Response {
    let body = |ui: &mut Ui| describe(ui, variant, description);
    framed(ui, variant, icon.map(Lead::Icon), title, |_| (), body).0.response
}

/// The description under the title, in its variant's colour.
fn describe(ui: &mut Ui, variant: AlertVariant, description: Option<&str>) {
    let Some(description) = description else { return };
    let t = theme::tokens(ui.ctx());
    let (_, colour) = alert_colours(&t, variant);
    let rich = RichText::new(description)
        .font(theme::regular(theme::size::XS))
        .color(colour)
        .line_height(Some(line::XS_RELAXED));
    ui.add(Label::new(rich).wrap());
}

/// The alert's frame, the action `add_action` draws at its top right (nothing for none), its icon
/// and title, then `add_body` below the title, kept clear of the action.
fn framed<A, R>(
    ui: &mut Ui,
    variant: AlertVariant,
    icon: Option<Lead>,
    title: Option<&str>,
    add_action: impl FnOnce(&mut Ui) -> A,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> (InnerResponse<R>, A) {
    let t = theme::tokens(ui.ctx());
    let (text, _) = alert_colours(&t, variant);
    let frame = Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(stroke::BORDER, t.border))
        .corner_radius(t.radius.lg)
        .inner_margin(theme::pad_xy(space::S2, space::S1_5));
    // The frame's fill goes in first, under the action drawn before the text.
    let mut prepared = frame.begin(ui);
    let content = &mut prepared.content_ui;
    let width = content.available_width();
    content.set_min_width(width);
    // The action at the padding's top right: top-1.5 right-2 inside the border.
    let mut corner = content
        .new_child(UiBuilder::new().max_rect(content.max_rect()).layout(Layout::right_to_left(Align::Min)));
    corner.spacing_mut().item_spacing.x = space::S1;
    let action = add_action(&mut corner);
    let drawn = corner.min_rect().width();
    // `ACTION_ROOM` from the border (the padding is in it already), or the action and `space::S2`.
    let room = match drawn > 0.0 {
        true => (drawn + space::S2).max(ACTION_ROOM - space::S2),
        false => 0.0,
    };
    let inner = content.scope(|ui| {
        ui.set_max_width(width - room);
        ui.horizontal_top(|ui| {
            // `space::S1_5` between the icon and the text.
            ui.spacing_mut().item_spacing.x = space::S1_5;
            if let Some(lead) = icon {
                let size = icon::MD;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(size, line::XS_RELAXED), Sense::hover());
                // Nudged down `space::S0_5` onto the first line.
                let at = Rect::from_min_size(rect.min + Vec2::new(0.0, space::S0_5), Vec2::splat(size));
                match lead {
                    Lead::Icon(icon) => paint_lucide(ui.painter(), at, icon, text),
                    Lead::Spinner => paint_spinner(ui, at, text),
                }
            }
            ui.vertical(|ui| {
                // `space::S0_5` between the title and the description.
                ui.spacing_mut().item_spacing.y = space::S0_5;
                if let Some(title) = title {
                    let rich = RichText::new(title)
                        .font(theme::medium(theme::size::XS))
                        .color(text)
                        .line_height(Some(line::XS_RELAXED));
                    ui.add(Label::new(rich).wrap());
                }
                add_body(ui)
            })
            .inner
        })
        .inner
    });
    let response = prepared.end(ui);
    (InnerResponse::new(inner.inner, response), action)
}
