//! A card that is one button: its media on a muted box, its title and a
//! line under it centred on the media, and a chevron at its end when it leads somewhere. The
//! sidebar's device card and Home's imports.

use egui::{Align, Id, Layout, Rect, RectAlign, Response, RichText, Sense, Ui, UiBuilder, Vec2, WidgetInfo};
use openspindle_present::{ActionVm, IconId, MediaVm};

use super::action::reason_tooltip;
use super::card::surface;
use super::lucide::paint_lucide;
use super::media::{MediaLook, paint_media};
use crate::Intents;
use crate::theme::{self, icon, space};

/// The media box's side.
const MEDIA: f32 = theme::media::MD;
/// The padding round the card's contents.
const PADDING: f32 = space::S3;

/// What a media card shows: its media, its title, a line under it, and a chevron at its end when
/// it leads somewhere. A title that is a placeholder is muted.
#[derive(Debug, Clone, Copy)]
pub struct MediaCard<'a> {
    pub media: &'a MediaVm,
    pub title: &'a str,
    pub placeholder: bool,
    pub description: Option<&'a str>,
    pub chevron: bool,
}

/// `card` across `ui`, named `id`: enabled as `action` is, hovered as a ghost button, its media a
/// unchanged while `action` is pending; a click emits its commands, its reason or what it does is
/// the tooltip.
pub fn media_card(
    ui: &mut Ui,
    id: Id,
    card: &MediaCard<'_>,
    action: &ActionVm,
    out: &mut Intents,
) -> Response {
    // Not faded while what it asks for is under way: the card keeps its picture and name.
    let shown = action.enabled() || action.pending();
    let response = ui.add_enabled_ui(shown, |ui| paint(ui, id, card)).inner;
    if response.clicked() && action.enabled() {
        out.extend(action.commands().cloned());
    }
    reason_tooltip(response, action, RectAlign::BOTTOM)
}

/// The card.
fn paint(ui: &mut Ui, id: Id, card: &MediaCard<'_>) -> Response {
    let MediaCard { media, title, placeholder, description, chevron } = *card;
    let t = theme::tokens(ui.ctx());
    let height = MEDIA + 2.0 * PADDING;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, title));
    let fill = match response.hovered() {
        true => t.ghost_hover(),
        false => t.card,
    };
    ui.painter().add(surface(&t, fill, 0.0).paint(rect));
    let inner = rect.shrink(PADDING);
    let media_rect = Rect::from_min_size(inner.min, Vec2::splat(MEDIA));
    paint_media(ui.painter(), media_rect, media, MediaLook::new(ui.ctx(), fill));
    let end = match chevron {
        true => {
            let at = Rect::from_min_size(
                egui::pos2(inner.right() - icon::LG, inner.center().y - icon::LG / 2.0),
                Vec2::splat(icon::LG),
            );
            paint_lucide(ui.painter(), at, IconId::ChevronRight, t.foreground);
            at.left() - space::S3
        }
        false => inner.right(),
    };
    // The title and the line under it (`space::S1` apart), centred on the media.
    let title_font = theme::medium(theme::size::SM);
    let line_font = theme::regular(theme::size::XS);
    let line_height = |text: &str, font: egui::FontId| {
        ui.painter().layout_no_wrap(text.to_owned(), font, t.card_foreground).size().y
    };
    let lines = line_height(title, title_font.clone())
        + description.map_or(0.0, |text| space::S1 + line_height(text, line_font.clone()));
    let text = Rect::from_min_max(
        egui::pos2(media_rect.right() + space::S3, inner.top()),
        egui::pos2(end, inner.bottom()),
    );
    let mut column = ui.new_child(UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
    column.add_space(((MEDIA - lines) / 2.0).max(0.0));
    column.spacing_mut().item_spacing.y = space::S1;
    let title_color = match placeholder {
        true => t.muted_foreground,
        false => t.card_foreground,
    };
    column.add(
        egui::Label::new(RichText::new(title).font(title_font).color(title_color))
            .truncate()
            .selectable(false),
    );
    if let Some(description) = description {
        column.add(
            egui::Label::new(RichText::new(description).font(line_font).color(t.muted_foreground))
                .truncate()
                .selectable(false),
        );
    }
    response
}
