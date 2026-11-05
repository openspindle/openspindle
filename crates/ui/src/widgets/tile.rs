//! A tile to choose (`TileVm`): its media on top, a radio before its title, the note under it and
//! its buttons at its foot, ringed while it is the one chosen; its tooltip says what it does.
//! Tiles are laid out in a grid by [`tile_grid`]. A strategy, an import choice and a flow's start
//! are all these.

use egui::{Align, Layout, Rect, RectAlign, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2};
use openspindle_present::TileVm;

use super::list::{ItemVariant, paint_item};
use super::media::{MediaLook, paint_media};
use super::radio::{RADIO, paint_radio};
use super::{ButtonVariant, action_button, reason_tooltip};
use crate::Intents;
use crate::theme::{self, line, opacity, space, stroke};

/// Space inside a tile and between its parts.
const PAD: f32 = space::S3;
/// A tile's media is this much as high as it is wide (3:2, as a strategy's picture).
const MEDIA_ASPECT: f32 = 2.0 / 3.0;

/// The most columns of `tile_grid` that are at least `min_width` wide in `width`, `gap` apart.
fn columns_in(width: f32, min_width: f32, gap: f32, most: usize) -> usize {
    let fit = ((width + gap) / (min_width + gap)).floor();
    (fit as usize).clamp(1, most.max(1))
}

/// `items` in a grid of at most `columns` columns, each at least `min_width` wide and all of one
/// width, `draw` drawing each in `width` points.
pub fn tile_grid<T>(
    ui: &mut Ui,
    min_width: f32,
    columns: usize,
    items: &[T],
    mut draw: impl FnMut(&mut Ui, &T, f32),
) {
    let gap = space::S3;
    let count = columns_in(ui.available_width(), min_width, gap, columns);
    let width = (ui.available_width() - gap * (count - 1) as f32) / count as f32;
    ui.spacing_mut().item_spacing = Vec2::splat(gap);
    for row in items.chunks(count) {
        ui.horizontal_top(|ui| {
            for item in row {
                ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    draw(ui, item, width);
                });
            }
        });
    }
}

/// `vm` as a tile `width` wide: choosing it emits its choice's commands, refused with the
/// reason as the tooltip while it is unavailable.
pub fn choice_tile(ui: &mut Ui, width: f32, vm: &TileVm, out: &mut Intents) {
    if draw_tile(ui, width, vm, vm.choice.selected, true, out) {
        out.extend(vm.choice.action.commands().cloned());
    }
}

/// [`choice_tile`] for a choice the caller keeps (a dialog's, which no command records): `chosen`
/// says whether it is the one chosen, and the result whether it was clicked, while its choice is
/// available. Its foot buttons are the caller's to draw.
pub fn kept_tile(ui: &mut Ui, width: f32, vm: &TileVm, chosen: bool, out: &mut Intents) -> bool {
    draw_tile(ui, width, vm, chosen, false, out)
}

/// Draws the tile; whether it was clicked while available.
fn draw_tile(ui: &mut Ui, width: f32, vm: &TileVm, chosen: bool, feet: bool, out: &mut Intents) -> bool {
    let t = theme::tokens(ui.ctx());
    let choose = &vm.choice.action;
    let enabled = choose.enabled();
    let inner_width = width - 2.0 * (PAD + stroke::BORDER);
    let media = Vec2::new(inner_width, (inner_width * MEDIA_ASPECT).round());
    let text_width = (inner_width - RADIO - space::S2).max(0.0);
    let describe = |text: &str| {
        let font = theme::regular(theme::size::XS);
        ui.painter().layout(text.to_owned(), font, t.muted_foreground, inner_width)
    };
    let note = vm.note.as_deref().map(describe);
    let mut height = 2.0 * (PAD + stroke::BORDER) + media.y + space::S2 + line::ROW;
    if let Some(galley) = &note {
        height += space::S1 + galley.size().y;
    }
    let foot = !vm.actions.is_empty() && feet;
    if foot {
        height += space::S2 + theme::CONTROL_HEIGHT;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut tile = ui.new_child(UiBuilder::new().max_rect(rect));
    if !enabled {
        tile.disable();
    }
    let response = tile.interact(rect, ui.make_persistent_id(("choice-tile", &vm.id)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, enabled, chosen, choose.label()));
    let hovered = enabled && response.hovered();
    paint_item(&tile, rect, ItemVariant::Outline, hovered, chosen);

    let inner = rect.shrink(stroke::BORDER + PAD);
    let picture = Rect::from_min_size(inner.min, media);
    // Inset in the tile, rounded on its own, over what the tile shows.
    let behind = match (chosen, hovered) {
        (true, _) => theme::over(t.card, t.muted, opacity::HALF),
        (false, true) => t.row_hover(),
        (false, false) => t.card,
    };
    paint_media(tile.painter(), picture, &vm.media, MediaLook::new(tile.ctx(), behind));
    let title_row = Rect::from_min_size(
        pos2(inner.left(), picture.bottom() + space::S2),
        Vec2::new(inner_width, line::ROW),
    );
    paint_radio(&tile, pos2(title_row.left() + RADIO / 2.0, title_row.center().y), chosen);
    let title = super::truncated(&tile, vm.title(), theme::medium(theme::size::XS), t.foreground, text_width);
    let at = pos2(title_row.left() + RADIO + space::S2, title_row.center().y - title.size().y / 2.0);
    tile.painter().galley(at, title, t.foreground);
    let mut y = title_row.bottom();
    if let Some(galley) = note {
        y += space::S1;
        let height = galley.size().y;
        tile.painter().galley(pos2(inner.left(), y), galley, t.muted_foreground);
        y += height;
    }
    if foot {
        let foot = Rect::from_min_max(pos2(inner.left(), y + space::S2), inner.max);
        let mut buttons =
            tile.new_child(UiBuilder::new().max_rect(foot).layout(Layout::left_to_right(Align::Center)));
        buttons.spacing_mut().item_spacing.x = space::S2;
        for action in &vm.actions {
            action_button(&mut buttons, action, ButtonVariant::Outline, out);
        }
    }
    let clicked = response.clicked() && enabled;
    match (&vm.hint, enabled) {
        (Some(hint), true) => super::tooltip(response, hint, RectAlign::BOTTOM),
        _ => reason_tooltip(response, choose, RectAlign::BOTTOM),
    };
    clicked
}
