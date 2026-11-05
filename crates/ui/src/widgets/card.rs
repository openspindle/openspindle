//! A card (on the card fill with a faint ring, padded by its `CardSize`), its
//! header, and a card placed over the view.

use egui::{
    Align, Area, Color32, Context, Frame, InnerResponse, Label, Layout, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};
use openspindle_present::{HeaderVm, IconId, StatusVm};

use super::hint::hint_label;
use super::media::{MediaLook, paint_media};
use super::{ButtonSize, ButtonVariant, action_icon_button};
use crate::Intents;
use crate::theme::{self, CONTROL_HEIGHT, Tokens, icon, space, stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CardSize {
    #[default]
    Default,
    /// 12 px padding and gap.
    Small,
}

impl CardSize {
    /// The padding inside it and the gap between its items (`space::S4`, small `space::S3`).
    pub const fn padding(self) -> f32 {
        match self {
            Self::Default => space::S4,
            Self::Small => space::S3,
        }
    }
}

/// A card's frame with `padding` points inside.
pub fn card_frame(t: &Tokens, padding: f32) -> Frame {
    surface(t, t.card, padding)
}

/// A floating surface (large radius, a faint ring) of `fill` with `padding`
/// points inside: a card, a popover, a floating card.
pub fn surface(t: &Tokens, fill: egui::Color32, padding: f32) -> Frame {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke::BORDER, t.ring()))
        .corner_radius(t.radius.lg)
        .inner_margin(theme::pad(padding))
}

/// A card over the 3D view or under the header (with a large shadow), its contents `width` wide
/// inside its padding.
pub fn overlay_frame(t: &Tokens, padding: f32) -> Frame {
    surface(t, t.card, padding).shadow(t.shadow_lg)
}

/// The room a frame takes around its contents, both sides together (its margin and its stroke).
pub fn frame_room(frame: &Frame) -> Vec2 {
    frame.total_margin().sum()
}

/// A card around `add_contents`, its items `space::S4` (`space::S3` small) apart.
pub fn card<R>(ui: &mut Ui, size: CardSize, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let t = theme::tokens(ui.ctx());
    card_frame(&t, size.padding()).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = size.padding();
        add_contents(ui)
    })
}

/// A card's header row, a control high: its title, led by
/// `icon` and explained by `hint`, at the start, and what `trailing` adds (actions, a badge) at
/// the end, right to left.
pub fn card_header_with<R>(
    ui: &mut Ui,
    icon_id: Option<IconId>,
    title: &str,
    hint: Option<&str>,
    trailing: impl FnOnce(&mut Ui) -> R,
) -> R {
    let t = theme::tokens(ui.ctx());
    let size = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        if let Some(icon_id) = icon_id {
            super::lucide::lucide(ui, icon_id, icon::LG, t.card_foreground);
        }
        hint_label(ui, title, theme::medium(theme::size::SM), t.card_foreground, hint);
        ui.with_layout(Layout::right_to_left(Align::Center), trailing).inner
    })
    .inner
}

/// A card's title (medium, at `size::SM`).
pub fn card_title(ui: &mut Ui, text: &str) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    ui.label(RichText::new(text).font(theme::medium(theme::size::SM)).color(t.card_foreground))
}

/// A card's header: `vm`'s media, title (explained by its
/// hint) and status in one row with its actions and close at the end, then its description.
pub fn card_header(ui: &mut Ui, vm: &HeaderVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    header(ui, vm, t.card_foreground, out);
}

/// A section's header: [`card_header`]'s row without the card around it.
pub fn section_header(ui: &mut Ui, vm: &HeaderVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    header(ui, vm, t.foreground, out);
}

/// A header's media box, on its muted ground.
const MEDIA: f32 = icon::XXL;

fn header(ui: &mut Ui, vm: &HeaderVm, colour: Color32, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let colour = match vm.muted {
        true => t.muted_foreground,
        false => colour,
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S1;
        let height = match vm.media {
            Some(_) => MEDIA.max(CONTROL_HEIGHT),
            None => CONTROL_HEIGHT,
        };
        let size = Vec2::new(ui.available_width(), height);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.x = space::S2;
            if let Some(media) = &vm.media {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(MEDIA), Sense::hover());
                paint_media(ui.painter(), rect, media, MediaLook::new(ui.ctx(), t.card));
            }
            // From the row's end: the close, the menu, the actions, then the status; the title
            // takes what is left, cut short beside them and wrapping without them.
            let alone = vm.status.is_none()
                && vm.actions.is_empty()
                && vm.icon_actions.is_empty()
                && vm.menu.is_none()
                && vm.toggle.is_none()
                && vm.close.is_none();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S1;
                if let Some(close) = &vm.close {
                    action_icon_button(ui, IconId::X, close, ButtonVariant::Ghost, ButtonSize::Sm, out);
                }
                if let Some(menu) = &vm.menu {
                    let id = ui.scope_id().with(("header menu", &menu.title));
                    super::action_menu_button(
                        ui,
                        id,
                        super::MenuTrigger::Icon(menu.icon),
                        &menu.title,
                        &menu.entries,
                        egui::RectAlign::BOTTOM_END,
                        out,
                    );
                }
                for action in vm.icon_actions.iter().rev() {
                    let icon = action.icon().unwrap_or(IconId::Plus);
                    action_icon_button(ui, icon, action, ButtonVariant::Ghost, ButtonSize::Sm, out);
                }
                for action in vm.actions.iter().rev() {
                    super::action_button_sized(ui, action, ButtonVariant::Ghost, ButtonSize::Sm, 0.0, out);
                }
                if let Some(toggle) = &vm.toggle {
                    super::toggle_inline(ui, toggle, out);
                }
                if let Some(status) = &vm.status {
                    status_of(ui, status);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let text = RichText::new(&vm.title).font(theme::medium(theme::size::SM)).color(colour);
                    let label = match alone {
                        true => Label::new(text).wrap(),
                        false => Label::new(text).truncate(),
                    };
                    let title = ui.add(label.sense(Sense::hover()));
                    if let Some(hint) = &vm.hint {
                        super::tooltip(title, hint, egui::RectAlign::TOP);
                    }
                });
            });
        });
        if let Some(description) = vm.description.as_deref().filter(|d| !d.is_empty()) {
            let text =
                RichText::new(description).font(theme::regular(theme::size::XS)).color(t.muted_foreground);
            ui.add(Label::new(text).wrap());
        }
    });
}

/// What follows a header's title: a badge, work under way, or a line in its severity's colour.
fn status_of(ui: &mut Ui, status: &StatusVm) {
    match status {
        StatusVm::Badge(badge) => {
            super::badge_vm(ui, badge);
        }
        StatusVm::Loading(loading) => {
            super::busy(ui, loading);
        }
        StatusVm::Line(line) => {
            super::status_text(ui, line);
        }
    }
}

/// A card placed over the view (with a large shadow): `add` fills it, `width` wide in all (None: as
/// wide as what it holds), in `area`, which its caller places. Keeps the 3D views' cubes clear of it; returns where it is.
pub fn overlay_card(
    ctx: &Context,
    area: Area,
    size: CardSize,
    width: Option<f32>,
    add: impl FnOnce(&mut Ui),
) -> Rect {
    let t = theme::tokens(ctx);
    let frame = overlay_frame(&t, size.padding());
    let room = frame_room(&frame).x;
    let shown = area.show(ctx, |ui| {
        frame.show(ui, |ui| {
            if let Some(width) = width {
                ui.set_width(width - room);
            }
            ui.spacing_mut().item_spacing.y = size.padding();
            add(ui);
        });
    });
    crate::viewport::keep_cubes_clear(ctx, shown.response.rect);
    shown.response.rect
}
