//! A program listed by line (`CodeListingVm`), virtualised and scrolling both ways: its headers,
//! the lines marked by what is found on them, the line on show highlighted and kept in view while
//! it moves, a mark where the dialect changed a line, and keyboard and click seek. The Job page's
//! G-code and the NC Source dialog are both this, over [`program_rows`](super::program_rows).

use std::sync::Arc;

use egui::{Id, Key, Modifiers, Rangef, Rect, RectAlign, ScrollArea, Sense, Ui, Vec2};
use openspindle_present::{CodeListingVm, IconId, ListingModel, ListingRow};

use super::menu::{context_menu, menu_entries};
use super::program_rows::{CODE_X, GAP, MARK, ROW, line_code, line_number, listing_header};
use crate::Intents;
use crate::theme::{self, icon, space};
use crate::widgets;

/// Lines moved by Page Up and Page Down.
const PAGE_LINES: u32 = 20;
/// A line's diagnostic mark at its start.
const DIAGNOSTIC_MARK: f32 = space::S0_5;

/// Where row `row` starts, from the top of the rows (headers and lines share one height).
fn row_top(row: usize) -> f32 {
    row as f32 * ROW
}

/// The row at `y` from the top of the rows.
fn row_at(model: &ListingModel, y: f32) -> usize {
    ((y / ROW).floor().max(0.0) as usize).min(model.row_count().saturating_sub(1))
}

/// What the listing last scrolled for: the line on show and the model (held, so a new one never
/// takes its address).
#[derive(Clone)]
struct Followed {
    line: Option<u32>,
    model: Arc<ListingModel>,
    follow: bool,
}

impl Followed {
    fn same(&self, other: &Self) -> bool {
        self.line == other.line && Arc::ptr_eq(&self.model, &other.model) && self.follow == other.follow
    }
}

/// `vm`'s program in the room `ui` has, named `id`: one tab stop whose arrows, Page Up, Page
/// Down, Home and End move the line on show, as does a click on a line, while `vm.seek` allows.
/// Returns the line the user moved it to.
pub fn code_listing(ui: &mut Ui, id: Id, vm: &CodeListingVm, out: &mut Intents) -> Option<u32> {
    let t = theme::tokens(ui.ctx());
    let model = &vm.model;
    let code_font = theme::mono(theme::size::XS);
    let seekable = vm.seek.as_ref().is_some_and(|seek| seek.allowed);
    // The widest line's width, measured once per line text.
    let widest_id = id.with(("widest", model.widest()));
    let widest = match ui.data(|d| d.get_temp::<f32>(widest_id)) {
        Some(width) => width,
        None => {
            let width = ui
                .painter()
                .layout_no_wrap(model.widest().to_owned(), code_font.clone(), t.foreground)
                .size()
                .x;
            ui.data_mut(|d| d.insert_temp(widest_id, width));
            width
        }
    };
    let content = Vec2::new(CODE_X + widest + space::S4, row_top(model.row_count()));
    let viewport_height = ui.available_height();
    let mut moved = None;

    // The keyboard moves the line on show while the list has focus.
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        // The arrows move the line on show rather than the focus.
        let filter =
            egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }
    let mut scroll_to: Option<u32> = None;
    if focused && seekable && model.line_count() > 0 {
        let line = vm.line.unwrap_or(0);
        let last = model.line_count();
        let target = ui.input_mut(|i| {
            let mut key = |key: Key| i.consume_key(Modifiers::NONE, key);
            if key(Key::ArrowDown) {
                Some(line.saturating_add(1))
            } else if key(Key::ArrowUp) {
                Some(line.saturating_sub(1))
            } else if key(Key::PageDown) {
                Some(line.saturating_add(PAGE_LINES))
            } else if key(Key::PageUp) {
                Some(line.saturating_sub(PAGE_LINES))
            } else if key(Key::Home) {
                Some(1)
            } else if key(Key::End) {
                Some(last)
            } else {
                None
            }
        });
        if let Some(target) = target {
            let next = target.clamp(1, last);
            moved = Some(next);
            scroll_to = Some(next);
        }
    }

    // With `follow`, the line on show is kept in view: when it, the program or `follow` changed and the line is out of
    // view, it scrolls to the middle.
    let followed_id = id.with("followed");
    let now = Followed { line: vm.line, model: Arc::clone(model), follow: vm.follow };
    let before = ui.data(|d| d.get_temp::<Followed>(followed_id));
    let changed = !before.is_some_and(|before| before.same(&now));
    ui.data_mut(|d| d.insert_temp(followed_id, now));
    let shown_id = id.with("shown");
    let shown = ui.data(|d| d.get_temp::<Rangef>(shown_id));
    let mut area = ScrollArea::both().id_salt(id).auto_shrink([false, false]);
    let line_rows = |line: u32| {
        let top = row_top(model.row_of_line(line));
        Rangef::new(top, top + ROW)
    };
    let in_view = |rows: Rangef| shown.is_some_and(|shown| rows.min >= shown.min && rows.max <= shown.max);
    if let Some(line) = scroll_to {
        let rows = line_rows(line);
        if let Some(shown) = shown
            && !in_view(rows)
        {
            let offset = match rows.min < shown.min {
                true => rows.min,
                false => rows.max - viewport_height,
            };
            area = area.vertical_scroll_offset(offset.max(0.0));
        }
    } else if let Some(line) = vm.line.filter(|&line| line >= 1 && changed && vm.follow) {
        let rows = line_rows(line);
        if !in_view(rows) {
            area = area.vertical_scroll_offset((rows.min - viewport_height / 2.0).max(0.0));
        }
    }

    let output = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.min_rect().min;
        let width = content.x.max(ui.available_width());
        let (all, _) = ui.allocate_exact_size(Vec2::new(width, content.y), Sense::hover());
        // The list's own widget, which holds the focus.
        let background = ui.interact(all, id, Sense::click());
        if background.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let first = row_at(model, viewport.min.y);
        let last = row_at(model, viewport.max.y);
        for index in first..=last {
            let Some(row) = model.row(index) else { continue };
            let top = origin.y + row_top(index);
            let rect = Rect::from_min_size(egui::pos2(all.left(), top), Vec2::new(width, ROW));
            match row {
                ListingRow::Header(header) => listing_header(ui, rect, header),
                ListingRow::Line { line, text, note, change } => {
                    if let Some(clicked) = line_row(ui, id, vm, seekable, rect, line, text, note, change, out)
                    {
                        moved = Some(clicked);
                    }
                }
            }
        }
        viewport.y_range()
    });
    ui.data_mut(|d| d.insert_temp(shown_id, output.inner));
    moved
}

/// A program line's row: its number, its change mark and its code; the line on show
/// highlighted, a diagnostic marked at its start. A click on a line focuses the list and returns
/// the line.
#[allow(clippy::too_many_arguments)]
fn line_row(
    ui: &mut Ui,
    id: Id,
    vm: &CodeListingVm,
    seekable: bool,
    rect: Rect,
    line: u32,
    text: &str,
    note: &str,
    change: Option<&str>,
    out: &mut Intents,
) -> Option<u32> {
    let t = theme::tokens(ui.ctx());
    let sense = match seekable {
        true => Sense::click(),
        false => Sense::hover(),
    };
    let response = ui.interact(rect, id.with(("line", line)), sense);
    // The line on show as a secondary button, the others ghost (`size="sm"`).
    if vm.line == Some(line) {
        ui.painter().rect_filled(rect, t.radius.md, t.secondary);
    } else if response.hovered() && seekable {
        ui.painter().rect_filled(rect, t.radius.md, t.ghost_hover());
    }
    if let Some(&severity) = vm.marks.get(&line) {
        let mark = Rect::from_min_size(rect.min, Vec2::new(DIAGNOSTIC_MARK, rect.height()));
        ui.painter().rect_filled(mark, 0.0, t.severity(severity));
    }
    line_number(ui, rect, line);
    if change.is_some() {
        let mark = Rect::from_center_size(
            egui::pos2(rect.left() + CODE_X - GAP - MARK / 2.0, rect.center().y),
            Vec2::splat(icon::SM),
        );
        widgets::paint_lucide(ui.painter(), mark, IconId::PencilLine, t.foreground);
    }
    let skipped = vm.start.is_some_and(|start| line < start);
    let (code, colour) = match (text.is_empty(), note.is_empty()) {
        (true, false) => (note, t.muted_foreground),
        _ if skipped => (text, t.muted_foreground),
        _ => (text, t.foreground),
    };
    line_code(ui, rect, code, colour);
    let clicked = response.clicked();
    if vm.start_from.is_some() {
        context_menu(&response, |ui| menu_entries(ui, &vm.line_menu(line), out));
    }
    if let Some(change) = change {
        widgets::tooltip(response, change, RectAlign::TOP_START);
    }
    if clicked {
        ui.memory_mut(|m| m.request_focus(id));
        return Some(line);
    }
    None
}
