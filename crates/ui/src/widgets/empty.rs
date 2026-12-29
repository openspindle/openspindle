//! An empty state: its media, a title and a description in a header at most `width::EMPTY_MAX`
//! wide, centred, then its content (an action).

use egui::{Align, Label, Layout, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};
use openspindle_present::{ActionVm, EmptyLook, EmptyVm, IconId};

use super::button::ButtonVariant;
use super::lucide::paint_lucide;
use crate::Intents;
use crate::theme::{self, icon, space, stroke, width};

/// An empty state from its view model, in its look: centred where it stands (Plain), centred in
/// a bordered frame (Outlined) or a muted line (Inline). Its actions (outline buttons) are in a row under its
/// text.
pub fn empty_vm(ui: &mut Ui, vm: &EmptyVm, out: &mut Intents) -> Response {
    match vm.look {
        EmptyLook::Plain => plain(ui, vm, out),
        EmptyLook::Outlined => outlined(ui, vm, out),
        EmptyLook::Inline => super::text::muted(ui, &vm.title),
    }
}

fn outlined(ui: &mut Ui, vm: &EmptyVm, out: &mut Intents) -> Response {
    let t = theme::tokens(ui.ctx());
    egui::Frame::new()
        .stroke(Stroke::new(stroke::BORDER, t.border))
        .corner_radius(t.radius.lg)
        .show(ui, |ui| plain(ui, vm, out))
        .response
}

fn plain(ui: &mut Ui, vm: &EmptyVm, out: &mut Intents) -> Response {
    let description = vm.description.as_deref();
    body(ui, |ui| {
        header(ui, vm.icon, &vm.title, description);
        if vm.actions.is_empty() {
            return;
        }
        ui.scope(|ui| {
            ui.set_max_width(width::EMPTY_MAX.min(ui.available_width()));
            // `space::S2` between the text and the actions.
            ui.spacing_mut().item_spacing.y = space::S2;
            actions_row(ui, &vm.actions, out);
        });
    })
    .0
}

/// `actions` side by side (`space::S2` apart), centred in the row: their width is measured the frame
/// before.
fn actions_row(ui: &mut Ui, actions: &[ActionVm], out: &mut Intents) {
    let id = ui.scope_id().with("empty-actions");
    let known: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    let inner = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        ui.add_space(((ui.available_width() - known) / 2.0).max(0.0));
        let start = ui.cursor().left();
        for action in actions {
            super::action::action_button(ui, action, ButtonVariant::Outline, out);
        }
        ui.cursor().left() - start - space::S2
    });
    let width = inner.inner.max(0.0);
    if (width - known).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(id, width));
        ui.ctx().request_repaint();
    }
}

/// The frame (`space::S6` padding), its items centred `space::S4` apart.
fn body<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> (Response, R) {
    let inner = egui::Frame::new().inner_margin(theme::pad(space::S6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = space::S4;
            add_contents(ui)
        })
        .inner
    });
    (inner.response, inner.inner)
}

/// The header: the media, the title and the description, `space::S1` apart.
fn header(ui: &mut Ui, media: Option<IconId>, title: &str, description: Option<&str>) {
    let t = theme::tokens(ui.ctx());
    ui.scope(|ui| {
        ui.set_max_width(width::EMPTY_MAX.min(ui.available_width()));
        ui.spacing_mut().item_spacing.y = space::S1;
        if let Some(icon) = media {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(icon::XXL), Sense::hover());
            ui.painter().rect_filled(rect, t.radius.md, t.muted);
            let at = Rect::from_center_size(rect.center(), Vec2::splat(icon::LG));
            paint_lucide(ui.painter(), at, icon, t.foreground);
            // Clear of the title.
            ui.add_space(space::S2);
        }
        let title = RichText::new(title).font(theme::medium(theme::size::SM)).color(t.foreground);
        ui.add(Label::new(title).wrap());
        if let Some(description) = description {
            let rich = RichText::new(description)
                .font(theme::regular(theme::size::XS))
                .color(t.muted_foreground)
                .line_height(Some(theme::line::XS_RELAXED));
            ui.add(Label::new(rich).wrap());
        }
    });
}
