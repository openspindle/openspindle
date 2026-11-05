//! A height map's colour-coded grid: its captions over it
//! (not when compact), a table of `TABLE_ROW` high rows with its cells `SPACING` apart, each
//! height tinted by its sign and size and an outlier as a destructive badge, the head row kept at
//! the top while the rows scroll, then the legend and how many were measured.

use egui::{Align, Color32, Id, Layout, Rect, RectAlign, ScrollArea, Sense, Ui, Vec2, pos2};
use openspindle_present::{HeightCellVm, HeightGridVm, HeightTint};

use super::badge::{BadgeVariant, badge_size, paint_badge};
use super::numeric::numeric_text;
use super::reading::medium_numeric;
use super::table::{CELL_PAD, TABLE_ROW};
use super::text::muted;
use super::tooltip;
use crate::theme::{self, Tokens, line, space};

/// The grid's scroll height.
const MAX_HEIGHT: f32 = 440.0;
/// The space around cells.
const SPACING: f32 = space::S0_5;
/// A value column's least width, and compact's.
const MIN_COLUMN: f32 = 64.0;
const MIN_COLUMN_COMPACT: f32 = 40.0;

/// The grid `vm` describes, named `id`, on a surface of `surface` (what shows between the head
/// row's cells while the rows scroll under it).
pub fn height_grid(ui: &mut Ui, id: Id, vm: &HeightGridVm, surface: Color32) {
    let t = theme::tokens(ui.ctx());
    if !vm.compact {
        caption_row(ui, &t, vm.caption, vm.axes, false);
    }
    // A value cell's least width and side padding: `space::S1` compact, else `CELL_PAD`.
    let (min_column, pad) = match vm.compact {
        true => (MIN_COLUMN_COMPACT, space::S1),
        false => (MIN_COLUMN, CELL_PAD),
    };
    let font = theme::regular(theme::size::XS);
    let widest = vm
        .rows
        .iter()
        .map(|row| row.label.as_str())
        .chain([vm.corner])
        .map(|text| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), t.foreground).size().x)
        .fold(0.0_f32, f32::max);
    let label_width = (widest + 2.0 * CELL_PAD).max(min_column);
    // The longest height's width, measured once: a map may have thousands of cells.
    let longest = vm.rows.iter().flat_map(|row| &row.cells).max_by_key(|cell| cell.text.chars().count());
    let text_width = longest.map_or(0.0, |cell| {
        ui.painter().layout_job(numeric_text(&cell.text, theme::size::XS, t.foreground)).size().x
    });
    let columns = vm.columns.len().max(1) as f32;
    let spacing = SPACING * (columns + 2.0);
    let least = min_column.max(text_width + 2.0 * pad);
    let column = ((ui.available_width() - label_width - spacing) / columns).max(least);
    let width = label_width + columns * column + spacing;
    let pitch = TABLE_ROW + SPACING;
    let height = (vm.rows.len() as f32 + 1.0) * pitch + SPACING;
    ScrollArea::both()
        .id_salt(id.with("grid"))
        .max_height(MAX_HEIGHT)
        .auto_shrink([false, true])
        .show_viewport(ui, |ui, viewport| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let origin = rect.min;
            let x_of = |index: usize| match index {
                0 => origin.x + SPACING,
                i => origin.x + SPACING + label_width + SPACING + (i - 1) as f32 * (column + SPACING),
            };
            // Only the rows in view are drawn.
            let first = ((viewport.min.y / pitch).floor().max(0.0) as usize).saturating_sub(1);
            let last = ((viewport.max.y / pitch).ceil().max(0.0) as usize).min(vm.rows.len());
            for (index, row) in vm.rows.iter().enumerate().take(last).skip(first) {
                let y = origin.y + SPACING + (index as f32 + 1.0) * pitch;
                let at = Rect::from_min_size(pos2(x_of(0), y), Vec2::new(label_width, TABLE_ROW));
                head(ui, &t, at, &row.label);
                for (column_index, cell) in row.cells.iter().enumerate() {
                    let at =
                        Rect::from_min_size(pos2(x_of(column_index + 1), y), Vec2::new(column, TABLE_ROW));
                    value_cell(ui, &t, id.with((index, column_index)), at, cell);
                }
            }
            // The head row stays at the top while the rows scroll (`th sticky top-0`).
            let y = origin.y + viewport.min.y.max(0.0);
            let band = Rect::from_min_size(pos2(origin.x, y), Vec2::new(width, TABLE_ROW + 2.0 * SPACING));
            ui.painter().rect_filled(band, 0.0, surface);
            let y = y + SPACING;
            let corner = Rect::from_min_size(pos2(x_of(0), y), Vec2::new(label_width, TABLE_ROW));
            head(ui, &t, corner, vm.corner);
            for (index, label) in vm.columns.iter().enumerate() {
                let at = Rect::from_min_size(pos2(x_of(index + 1), y), Vec2::new(column, TABLE_ROW));
                head(ui, &t, at, label);
            }
        });
    caption_row(ui, &t, &vm.legend, &vm.measured, true);
}

/// A table head (left-aligned, medium, on the background), its numerals in the numeral font.
fn head(ui: &Ui, t: &Tokens, at: Rect, text: &str) {
    ui.painter().rect_filled(at, 0.0, t.background);
    let galley = ui.painter().layout_job(medium_numeric(text, theme::size::XS, t.foreground));
    let position = pos2(at.left() + CELL_PAD, at.center().y - galley.size().y / 2.0);
    ui.painter().galley(position, galley, t.foreground);
}

/// A height, centred and tinted by its sign and size (an outlier as a destructive badge), its
/// position and value as the tooltip.
fn value_cell(ui: &Ui, t: &Tokens, id: Id, at: Rect, cell: &HeightCellVm) {
    let (fill, colour) = match cell.tint {
        HeightTint::Unmeasured => (t.muted, t.muted_foreground),
        HeightTint::Below(level) => (t.height_tint(true, level), t.foreground),
        HeightTint::Above(level) => (t.height_tint(false, level), t.foreground),
    };
    ui.painter().rect_filled(at, 0.0, fill);
    match cell.outlier {
        true => {
            let badge = Rect::from_center_size(at.center(), badge_size(ui, &cell.text));
            paint_badge(ui, badge, &cell.text, BadgeVariant::Destructive);
        }
        false => {
            let galley = ui.painter().layout_job(numeric_text(&cell.text, theme::size::XS, colour));
            ui.painter().galley(at.center() - galley.size() / 2.0, galley, colour);
        }
    }
    let response = ui.interact(at, id, Sense::hover());
    tooltip(response, &cell.tooltip, RectAlign::TOP);
}

/// Two captions on a row, at its start and end; the end
/// one in numerals when `numeric`.
fn caption_row(ui: &mut Ui, t: &Tokens, start: &str, end: &str, numeric: bool) {
    let row = Vec2::new(ui.available_width(), line::XS);
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        muted(ui, start);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match numeric {
            true => {
                ui.label(numeric_text(end, theme::size::XS, t.muted_foreground));
            }
            false => {
                muted(ui, end);
            }
        });
    });
}
