//! A model's card (`ModelCardVm`): its picture, its name and details, and its actions, as a tile
//! with the picture on top, in a grid of them (`model_tiles`). It draws what its view
//! model says and pushes the commands it carries; a card with an `open` action is a control
//! itself, faded while that action is unavailable. Its actions show while the pointer is over the
//! card, and with `open` they are the card's right-click menu.

use egui::{
    Align, CornerRadius, Id, Layout, Rect, RectAlign, Response, RichText, Sense, TextWrapMode, Ui, UiBuilder,
    Vec2, WidgetInfo,
};
use openspindle_present::{ActionVm, HomeCardVm, ModelCardVm, ModelPictureVm};

use super::list::{ItemVariant, paint_item};
use super::tool_card::TITLE_LINE;
use super::{
    ButtonSize, ButtonVariant, MediaLook, action_icon_button, action_menu_item, context_menu, numeric_text,
    paint_model_picture, paint_spinner, tile_grid, tooltip,
};
use crate::Intents;
use crate::theme::{self, icon, line, space, stroke};

/// Space in a card and between its parts.
const GAP: f32 = space::S3;
/// The most tiles a row has and the least width of one.
const COLUMNS: usize = 4;
const TILE_MIN: f32 = 180.0;
/// A tile's picture's height for its width (16:9, as projects' are drawn).
const TILE_ASPECT: f32 = 9.0 / 16.0;
/// The name's line, the details' and the space between them.
const NAME_LINE: f32 = TITLE_LINE;
const DETAILS_LINE: f32 = line::XS_RELAXED;
const LINE_GAP: f32 = space::S1;
/// The actions' buttons.
const BUTTON: ButtonSize = ButtonSize::Sm;

/// `tiles` in a grid of model tiles (Home's sections, the Models dialog): each tile's picture on
/// top, to the tile's edges, its name and details under it. The actions show over the picture's
/// top end while the tile is hovered.
pub fn model_tiles(ui: &mut Ui, tiles: &[HomeCardVm], out: &mut Intents) {
    tile_grid(ui, TILE_MIN, COLUMNS, tiles, |ui, tile, width| {
        ui.push_id(&tile.key, |ui| model_tile(ui, width, &tile.card, out));
    });
}

/// A tile `width` wide.
fn model_tile(ui: &mut Ui, width: f32, vm: &ModelCardVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let id = ui.scope_id().with("model-tile");
    // Inside the border, its top corners the tile's.
    let inset = stroke::BORDER;
    let radius = CornerRadius { nw: t.radius.md, ne: t.radius.md, sw: 0, se: 0 };
    let picture_width = width - 2.0 * inset;
    let picture = Vec2::new(picture_width, (picture_width * TILE_ASPECT).round());
    let details = match vm.details {
        Some(_) => LINE_GAP + DETAILS_LINE,
        None => 0.0,
    };
    let height = inset + picture.y + GAP + NAME_LINE + details + GAP;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);
    let mut card = card_ui(ui, rect, vm);
    let opened = frame(&mut card, id, rect, vm);
    let media = Rect::from_min_size(rect.min + Vec2::splat(inset), picture);
    paint_picture(&card, media, &vm.picture, radius);
    paint_opening(&card, media, vm);
    if hovered {
        let over = media.shrink(space::S2);
        let mut actions =
            ui.new_child(UiBuilder::new().max_rect(over).layout(Layout::right_to_left(Align::Min)));
        actions.spacing_mut().item_spacing.x = space::S1;
        icon_buttons(&mut actions, &vm.actions, ButtonVariant::Secondary, out);
    }
    let text =
        Rect::from_min_max(egui::pos2(rect.left() + GAP, media.bottom() + GAP), rect.max - Vec2::splat(GAP));
    let mut child = card.new_child(UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = LINE_GAP;
    name_line(&mut child, vm);
    if let Some(details) = &vm.details {
        details_line(&mut child, details);
    }
    finish(opened.as_ref(), vm, out);
}

/// The actions as ghost or `variant` icon buttons, the first at the end of a right-to-left layout.
fn icon_buttons(ui: &mut Ui, actions: &[ActionVm], variant: ButtonVariant, out: &mut Intents) {
    for action in actions {
        if let Some(icon) = action.icon() {
            action_icon_button(ui, icon, action, variant, BUTTON, out);
        }
    }
}

/// Where a card's frame, picture and text are drawn: faded, as egui fades a disabled Ui, while
/// its `open` action is unavailable (not while it is under way, which its picture shows).
fn card_ui(ui: &mut Ui, rect: Rect, vm: &ModelCardVm) -> Ui {
    let mut card = ui.new_child(UiBuilder::new().max_rect(rect));
    if !vm.enabled() && !opening(vm) {
        card.disable();
    }
    card
}

/// Whether what choosing the card does is under way.
fn opening(vm: &ModelCardVm) -> bool {
    vm.open.as_ref().is_some_and(ActionVm::pending)
}

/// A spinner over the middle of the card's picture, on the muted ground, while what choosing it
/// does is under way.
fn paint_opening(ui: &Ui, picture: Rect, vm: &ModelCardVm) {
    if !opening(vm) {
        return;
    }
    let t = theme::tokens(ui.ctx());
    let ground = Rect::from_center_size(picture.center(), Vec2::splat(icon::XXL));
    ui.painter().rect_filled(ground, t.radius.md, t.muted);
    paint_spinner(ui, Rect::from_center_size(picture.center(), Vec2::splat(icon::LG)), t.muted_foreground);
}

/// The card's frame (hovered while it is a control), and its response when it is one: a button
/// named by the card's name.
fn frame(card: &mut Ui, id: Id, rect: Rect, vm: &ModelCardVm) -> Option<Response> {
    let opened = vm.open.as_ref().map(|_| card.interact(rect, id.with("open"), Sense::click()));
    if let Some(opened) = &opened {
        opened.widget_info(|| WidgetInfo::labeled(egui::Role::Button, vm.enabled(), &vm.name));
    }
    let hovered = vm.enabled() && opened.as_ref().is_some_and(Response::hovered);
    paint_item(card, rect, ItemVariant::Outline, hovered, false);
    opened
}

/// Emits the card's commands when it was clicked, shows its tooltip, and opens its right-click
/// menu: what choosing it does, then its actions.
fn finish(card: Option<&Response>, vm: &ModelCardVm, out: &mut Intents) {
    let (Some(card), Some(open)) = (card, &vm.open) else { return };
    if card.clicked() && open.enabled() {
        for command in open.commands() {
            out.push(command.clone());
        }
    }
    if let Some(tip) = open.tip() {
        tooltip(card.clone(), tip, RectAlign::TOP);
    }
    if vm.actions.is_empty() {
        return;
    }
    context_menu(card, |ui| {
        action_menu_item(ui, None, open, None, None, out);
        for action in &vm.actions {
            action_menu_item(ui, None, action, None, None, out);
        }
    });
}

fn name_line(ui: &mut Ui, vm: &ModelCardVm) {
    let t = theme::tokens(ui.ctx());
    let width = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(width, NAME_LINE), Layout::left_to_right(Align::Center), |ui| {
        let name = RichText::new(&vm.name).font(theme::medium(theme::size::XS)).color(t.foreground);
        ui.add(egui::Label::new(name).wrap_mode(TextWrapMode::Truncate).selectable(false));
    });
}

fn details_line(ui: &mut Ui, details: &str) {
    let t = theme::tokens(ui.ctx());
    ui.add(
        egui::Label::new(numeric_text(details, theme::size::XS, t.muted_foreground))
            .wrap_mode(TextWrapMode::Truncate)
            .selectable(false),
    );
}

/// A picture in `rect` on the muted ground pictures are drawn on, its corners `radius`.
fn paint_picture(ui: &Ui, rect: Rect, vm: &ModelPictureVm, radius: CornerRadius) {
    let t = theme::tokens(ui.ctx());
    let look = MediaLook::new(ui.ctx(), t.card).with_radius(radius);
    paint_model_picture(ui.painter(), rect, vm, look);
}
