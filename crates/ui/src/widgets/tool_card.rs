//! A tool card: the one card a tool shows as, wherever one is shown or chosen (an
//! operation's and a setup's tools, the PCB importer and its tool chooser, the Device Tool card,
//! Tool Selection, the tool change).

use egui::{Align, Layout, Pos2, Rect, Response, Sense, Ui, UiBuilder, Vec2};
use openspindle_present::{IconId, ToolCardVm};

use super::item;
use super::list::{ItemVariant, paint_item};
use super::media::{MediaLook, paint_tool_media};
use super::tool_picture::ToolFrame;
use crate::Intents;
use crate::theme::{self, icon, line, space, stroke};
use crate::widgets::{self, BadgeVariant, numeric_text, truncated};

/// The picture.
const MEDIA: Vec2 = Vec2::new(space::S6, 40.0);
/// An item's title line (at `size::XS`, snug), the tool's name and a model's.
pub(super) const TITLE_LINE: f32 = 16.5;
/// A tool card (a small outline item): the picture, the name and size, and at its
/// end what marks it, the slot's badge and the chosen tool's check. A ghost
/// button emitting its action when it has one, faded while that is unavailable; without one it
/// only shows the tool.
pub fn tool_card(ui: &mut Ui, vm: &ToolCardVm, out: &mut Intents) {
    paint(ui, vm, vm.action.is_some(), out);
}

/// [`tool_card`] as a button even without an action, for a click its caller answers (a tool
/// whose cutting preset is asked next); returns the card's response.
pub fn tool_card_button(ui: &mut Ui, vm: &ToolCardVm, out: &mut Intents) -> Response {
    paint(ui, vm, true, out)
}

fn paint(ui: &mut Ui, vm: &ToolCardVm, button: bool, out: &mut Intents) -> Response {
    let t = theme::tokens(ui.ctx());
    let (pad_x, pad_y) = item::PADDING;
    let height = 2.0 * (stroke::BORDER + pad_y) + MEDIA.y;
    let (rect, area) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let enabled = vm.action.as_ref().is_none_or(|action| action.enabled());
    // A card whose action is unavailable fades as egui fades a disabled Ui.
    let mut card = ui.new_child(UiBuilder::new().max_rect(rect));
    if !enabled {
        card.disable();
    }
    let sense = match button {
        true => Sense::click(),
        false => Sense::hover(),
    };
    let response = card.interact(rect, area.id.with("card"), sense);
    paint_item(&card, rect, ItemVariant::Outline, button && enabled && response.hovered(), false);
    let inner = rect.shrink(stroke::BORDER).shrink2(Vec2::new(pad_x, pad_y));
    let media = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - MEDIA.y / 2.0), MEDIA);
    let look = MediaLook::new(card.ctx(), t.card).with_tool(ToolFrame::Cutting);
    paint_tool_media(card.painter(), media, vm.picture.as_ref(), look);
    // The marks, `space::S2` apart, at the top, right to left: the check, the slot, the mark.
    let mut actions =
        card.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Min)));
    actions.spacing_mut().item_spacing.x = space::S2;
    if vm.selected {
        widgets::lucide(&mut actions, IconId::Check, icon::LG, t.foreground);
    }
    if let Some(slot) = &vm.slot {
        widgets::badge(&mut actions, slot, BadgeVariant::Default);
    }
    if let Some(badge) = &vm.badge {
        widgets::badge(&mut actions, badge, BadgeVariant::Outline);
    }
    let used = actions.min_rect();
    let right = match used.width() > 0.0 {
        true => used.left() - item::GAP,
        false => inner.right(),
    };
    // The name over the size, `space::S1` apart, centred on the picture (`item::GAP` after it).
    let text_left = media.right() + item::GAP;
    let width = (right - text_left).max(0.0);
    let title = truncated(&card, &vm.name, theme::medium(theme::size::XS), t.foreground, width);
    let lines = match vm.details.is_empty() {
        true => TITLE_LINE,
        false => TITLE_LINE + space::S1 + line::XS_RELAXED,
    };
    let top = inner.center().y - lines / 2.0;
    let title_at = Pos2::new(text_left, top + (TITLE_LINE - title.size().y) / 2.0);
    card.painter().galley(title_at, title, t.foreground);
    if !vm.details.is_empty() {
        let mut job = numeric_text(&vm.details, theme::size::XS, t.muted_foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let details = card.painter().layout_job(job);
        let details_top = top + TITLE_LINE + space::S1;
        let details_at = Pos2::new(text_left, details_top + (line::XS_RELAXED - details.size().y) / 2.0);
        card.painter().galley(details_at, details, t.muted_foreground);
    }
    if let Some(action) = &vm.action {
        if response.clicked() {
            out.extend(action.commands().cloned());
        }
        if let Some(tip) = action.tip() {
            widgets::tooltip(response.clone(), tip, egui::RectAlign::TOP);
        }
    }
    response
}
