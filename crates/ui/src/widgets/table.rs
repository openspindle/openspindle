//! A table (rows `TABLE_ROW` high, a rule under each row but the last), drawn
//! from a `TableVm`: its column heads (sortable), its rows (selectable, clickable, with row
//! actions and a menu) and a cell of any kind. A two-column one of what changes is
//! [`value_table`]; the row measures the cards' own tables use are exported too.

use egui::{Align, Id, Layout, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2};
use openspindle_present::{
    CellAlign, CellVm, ColumnWidth, FieldKindVm, IconId, SortDirection, TableColumnVm, TableRowVm, TableVm,
};

use super::lucide::paint_lucide;
use super::numeric::numeric_text;
use super::radio::{RADIO, paint_radio};
use super::{
    ButtonSize, ButtonVariant, action_icon_button, axis_label, badge_vm, context_menu, menu_entries,
};
use crate::Intents;
use crate::theme::{self, icon, space, stroke, width};

/// A row's height: a cell's padding around a line of `size::XS` text.
pub const TABLE_ROW: f32 = 40.0;
/// A cell's padding at its sides.
pub const CELL_PAD: f32 = space::S2;

/// A media cell's box.
const MEDIA: f32 = icon::XXL;

/// `vm` across `ui`, named `id`.
pub fn table(ui: &mut Ui, id: Id, vm: &TableVm, out: &mut Intents) {
    let total = ui.available_width();
    let widths = column_widths(ui, vm, total);
    let actions = actions_width(vm);
    let headed = vm.columns.iter().any(|column| !column.label.is_empty());
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if headed {
            head(ui, vm, &widths, total, out);
        }
        let last = vm.rows.len().saturating_sub(1);
        for (n, row) in vm.rows.iter().enumerate() {
            let row_id = id.with(&row.id);
            body_row(ui, row_id, vm, row, &widths, actions, total, n < last, out);
        }
    });
}

/// A table of `len` rows under the heads of `head`'s columns, scrolling: only the rows in view
/// are made, by `row` as they are drawn, so a long list costs what shows. A fitted column is as
/// wide as its label or the first row's cell, the same while it scrolls.
pub fn virtual_table(
    ui: &mut Ui,
    id: Id,
    head: &TableVm,
    len: usize,
    row: impl Fn(usize) -> Option<TableRowVm>,
    out: &mut Intents,
) {
    let total = ui.available_width();
    let sample = TableVm { columns: head.columns.clone(), rows: row(0).into_iter().collect() };
    let widths = column_widths(ui, &sample, total);
    let actions = actions_width(&sample);
    ui.spacing_mut().item_spacing.y = 0.0;
    if sample.columns.iter().any(|column| !column.label.is_empty()) {
        self::head(ui, &sample, &widths, total, out);
    }
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show_rows(
        ui,
        TABLE_ROW,
        len,
        |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for n in range {
                if let Some(shown) = row(n) {
                    body_row(ui, id.with(&shown.id), &sample, &shown, &widths, actions, total, true, out);
                }
            }
        },
    );
}

/// The width of each column: a fitted one as wide as its widest cell or label, the filling ones
/// an equal share of what is left (and of the room a row's actions leave).
fn column_widths(ui: &Ui, vm: &TableVm, total: f32) -> Vec<f32> {
    let actions = actions_width(vm);
    let fits: Vec<Option<f32>> = vm
        .columns
        .iter()
        .enumerate()
        .map(|(n, column)| match column.width {
            ColumnWidth::Fit => Some(fit_width(ui, vm, n, column)),
            ColumnWidth::Fill => None,
        })
        .collect();
    let fixed: f32 = fits.iter().flatten().sum();
    let filling = fits.iter().filter(|fit| fit.is_none()).count().max(1) as f32;
    let share = ((total - actions - fixed) / filling).max(0.0);
    fits.into_iter().map(|fit| fit.unwrap_or(share)).collect()
}

/// A fitted column's width: its widest cell or its label, with the padding at both sides.
fn fit_width(ui: &Ui, vm: &TableVm, n: usize, column: &TableColumnVm) -> f32 {
    let t = theme::tokens(ui.ctx());
    let label = ui
        .painter()
        .layout_no_wrap(column.label.clone(), theme::medium(theme::size::XS), t.foreground)
        .size()
        .x;
    let sort = match column.sort {
        Some(_) => icon::SM + space::S1,
        None => 0.0,
    };
    let cells = vm.rows.iter().filter_map(|row| row.cells.get(n)).map(|cell| cell_width(ui, cell));
    let widest = cells.fold(label + sort, f32::max);
    widest + 2.0 * CELL_PAD
}

/// What a cell takes.
fn cell_width(ui: &Ui, cell: &CellVm) -> f32 {
    let t = theme::tokens(ui.ctx());
    let text = |text: &str| {
        ui.painter().layout_no_wrap(text.to_owned(), theme::regular(theme::size::XS), t.foreground).size().x
    };
    // A value is drawn with its numerals in the numeric face, which is wider than the text face.
    let numeric =
        |value: &str| ui.painter().layout_job(numeric_text(value, theme::size::XS, t.foreground)).size().x;
    match cell {
        CellVm::Empty => 0.0,
        CellVm::Text(value) => text(value),
        CellVm::Numeric(value) => numeric(value),
        CellVm::Titled { title, description, checked } => {
            let check = match checked {
                true => icon::MD + space::S1,
                false => 0.0,
            };
            (text(title) + check).max(text(description))
        }
        CellVm::Media(_) => MEDIA,
        CellVm::Xyz(xyz) => {
            xyz.axes().into_iter().map(|(_, value)| numeric(value) + icon::LG + space::S1 + space::S3).sum()
        }
        CellVm::Badge(badge) => text(&badge.label) + 2.0 * space::S2 + icon::LG,
        CellVm::Control(FieldKindVm::Check(_)) => icon::LG,
        CellVm::Control(_) => width::CONTROL_S,
        CellVm::Choice(_) => RADIO,
    }
}

/// The room the rows' actions take at their end, the same in every row.
fn actions_width(vm: &TableVm) -> f32 {
    let count = vm.rows.iter().map(|row| row.actions.iter().filter(|a| a.icon().is_some()).count()).max();
    match count {
        None | Some(0) => 0.0,
        Some(n) => n as f32 * ButtonSize::Sm.height() + (n - 1) as f32 * space::S1 + CELL_PAD,
    }
}

/// The column heads, a rule under them.
fn head(ui: &mut Ui, vm: &TableVm, widths: &[f32], total: f32, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, TABLE_ROW), Sense::hover());
    let mut x = rect.left();
    for (n, (column, &w)) in vm.columns.iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top()), Vec2::new(w, TABLE_ROW));
        x += w;
        let inner = cell.shrink2(Vec2::new(CELL_PAD, 0.0));
        let head_id = ui.scope_id().with(("head", n));
        let response = column.sort.as_ref().map(|_| ui.interact(cell, head_id, Sense::click()));
        let galley =
            ui.painter().layout_no_wrap(column.label.clone(), theme::medium(theme::size::XS), t.foreground);
        let sorted = column.sorted.map(|direction| match direction {
            SortDirection::Ascending => IconId::ArrowUp,
            SortDirection::Descending => IconId::ArrowDown,
        });
        let arrow = icon::SM + space::S1;
        let used = galley.size().x + sorted.map_or(0.0, |_| arrow);
        let start = match column.align {
            CellAlign::Start => inner.left(),
            CellAlign::End => inner.right() - used,
        };
        ui.painter().galley(
            pos2(start, cell.center().y - galley.size().y / 2.0),
            galley.clone(),
            t.foreground,
        );
        if let Some(arrow_icon) = sorted {
            let at = Rect::from_center_size(
                pos2(start + galley.size().x + space::S1 + icon::SM / 2.0, cell.center().y),
                Vec2::splat(icon::SM),
            );
            paint_lucide(ui.painter(), at, arrow_icon, t.foreground);
        }
        if let Some(response) = response {
            response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &column.label));
            if let Some(sort) = column.sort.as_ref().filter(|sort| response.clicked() && sort.enabled()) {
                out.extend(sort.commands().cloned());
            }
            if let Some(hint) = &column.hint {
                super::tooltip(response, hint, egui::RectAlign::TOP);
            }
        } else if let Some(hint) = &column.hint {
            let area = ui.interact(cell, ui.scope_id().with(("head-hint", n)), Sense::hover());
            super::tooltip(area, hint, egui::RectAlign::TOP);
        }
    }
    table_rule(ui, rect);
}

/// A body row: its fill while selected or hovered, its cells, its actions while hovered, a rule
/// under it unless `rule` is false.
#[allow(clippy::too_many_arguments)]
fn body_row(
    ui: &mut Ui,
    id: Id,
    vm: &TableVm,
    row: &TableRowVm,
    widths: &[f32],
    actions: f32,
    total: f32,
    rule: bool,
    out: &mut Intents,
) {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, TABLE_ROW), Sense::hover());
    let clickable = row.open.is_some() || !row.menu.is_empty();
    let sense = match clickable {
        true => Sense::click(),
        false => Sense::hover(),
    };
    let enabled = row.open.as_ref().is_none_or(|open| open.enabled());
    let response = ui.interact(rect, id, sense);
    if row.selected {
        ui.painter().rect_filled(rect, 0.0, t.row_selected());
    } else if row.open.is_some() && enabled && response.hovered() {
        ui.painter().rect_filled(rect, 0.0, t.row_hover());
    }
    let mut x = rect.left();
    for (n, (column, &w)) in vm.columns.iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top()), Vec2::new(w, TABLE_ROW));
        x += w;
        if let Some(content) = row.cells.get(n) {
            let inner = cell.shrink2(Vec2::new(CELL_PAD, 0.0));
            draw_cell(ui, id.with(n), inner, column.align, content, out);
        }
    }
    if actions > 0.0 && ui.rect_contains_pointer(rect) {
        let end = Rect::from_min_max(
            pos2(rect.right() - actions, rect.top()),
            pos2(rect.right() - CELL_PAD, rect.bottom()),
        );
        let mut buttons =
            ui.new_child(UiBuilder::new().max_rect(end).layout(Layout::right_to_left(Align::Center)));
        buttons.spacing_mut().item_spacing.x = space::S1;
        for action in &row.actions {
            if let Some(icon) = action.icon() {
                action_icon_button(&mut buttons, icon, action, ButtonVariant::Ghost, ButtonSize::Sm, out);
            }
        }
    }
    if let Some(open) = row.open.as_ref().filter(|open| response.clicked() && open.enabled()) {
        out.extend(open.commands().cloned());
    }
    if let Some(open) = &row.open {
        super::reason_tooltip(response.clone(), open, egui::RectAlign::TOP);
    }
    if !row.menu.is_empty() {
        context_menu(&response, |ui| menu_entries(ui, &row.menu, out));
    }
    if rule {
        table_rule(ui, rect);
    }
}

/// `cell` in `rect`, at its column's side.
fn draw_cell(ui: &mut Ui, id: Id, rect: Rect, align: CellAlign, cell: &CellVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let layout = match align {
        CellAlign::Start => Layout::left_to_right(Align::Center),
        CellAlign::End => Layout::right_to_left(Align::Center),
    };
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        ui.spacing_mut().item_spacing.x = space::S1;
        match cell {
            CellVm::Empty => {}
            CellVm::Text(value) => {
                let text = RichText::new(value).font(theme::regular(theme::size::XS)).color(t.foreground);
                ui.add(egui::Label::new(text).truncate().selectable(false));
            }
            CellVm::Titled { title, description, checked } => {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = space::S1;
                    ui.spacing_mut().interact_size.y = theme::line::XS;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::S1;
                        if *checked {
                            super::lucide(ui, IconId::Check, icon::MD, t.foreground);
                        }
                        let name =
                            RichText::new(title).font(theme::medium(theme::size::XS)).color(t.foreground);
                        ui.add(egui::Label::new(name).truncate().selectable(false));
                    });
                    let rich = RichText::new(description)
                        .font(theme::regular(theme::size::XS))
                        .color(t.muted_foreground);
                    ui.add(egui::Label::new(rich).truncate().selectable(false));
                });
            }
            CellVm::Numeric(value) => {
                ui.add(
                    egui::Label::new(numeric_text(value, theme::size::XS, t.foreground))
                        .truncate()
                        .selectable(false),
                );
            }
            CellVm::Media(media) => {
                let (box_, _) = ui.allocate_exact_size(Vec2::splat(MEDIA), Sense::hover());
                let look = super::MediaLook::new(ui.ctx(), t.card);
                super::paint_media(ui.painter(), box_, media, look);
            }
            CellVm::Xyz(xyz) => {
                let axes = xyz.axes();
                // Laid out from the cell's side: the end reads right to left.
                let ordered: Vec<_> = match align {
                    CellAlign::Start => axes,
                    CellAlign::End => axes.into_iter().rev().collect(),
                };
                for (axis, value) in ordered {
                    match align {
                        CellAlign::Start => {
                            axis_label(ui, axis);
                            ui.label(numeric_text(value, theme::size::XS, t.foreground));
                        }
                        CellAlign::End => {
                            ui.label(numeric_text(value, theme::size::XS, t.foreground));
                            axis_label(ui, axis);
                        }
                    }
                    ui.add_space(space::S2);
                }
            }
            CellVm::Badge(badge) => {
                badge_vm(ui, badge);
            }
            CellVm::Control(kind) => control(ui, id, kind, out),
            CellVm::Choice(choice) => {
                let (box_, response) = ui.allocate_exact_size(Vec2::splat(RADIO), Sense::click());
                response.widget_info(|| {
                    WidgetInfo::selected(
                        egui::Role::RadioButton,
                        choice.action.enabled(),
                        choice.selected,
                        choice.action.label(),
                    )
                });
                paint_radio(ui, box_.center(), choice.selected);
                if response.clicked() && choice.action.enabled() {
                    out.extend(choice.action.commands().cloned());
                }
                super::reason_tooltip(response, &choice.action, egui::RectAlign::TOP);
            }
        }
    });
}

/// A control in a cell, without a label of its own: its column names it.
fn control(ui: &mut Ui, id: Id, kind: &FieldKindVm, out: &mut Intents) {
    let fill = ui.available_width();
    match kind {
        FieldKindVm::Text(field) => {
            super::commit_text(ui, id, field, out);
        }
        FieldKindVm::Number(field) => {
            super::number_field(ui, id, field, out);
        }
        FieldKindVm::Select(select) => {
            super::action_select(ui, id, None, select, fill, out);
        }
        FieldKindVm::Check(toggle) => {
            super::check_row(
                ui,
                &openspindle_present::ToggleVm { label: String::new(), ..toggle.clone() },
                out,
            );
        }
        FieldKindVm::Action { action, .. } => {
            super::action_button(ui, action, ButtonVariant::Outline, out);
        }
        FieldKindVm::TextArea { .. }
        | FieldKindVm::Axes(_)
        | FieldKindVm::Switch(_)
        | FieldKindVm::Checks(_)
        | FieldKindVm::Reading(_)
        | FieldKindVm::Xyz(_)
        | FieldKindVm::Tool { .. } => {
            log::warn!("A table cell cannot hold the control {}", kind.label());
        }
    }
}

/// A table of `columns` over `rows` of (label, value): the labels at the start, the values
/// right-aligned (what a write changes, from → to).
pub fn value_table<'a>(
    ui: &mut Ui,
    columns: [&str; 2],
    rows: impl ExactSizeIterator<Item = (&'a str, &'a str)>,
) {
    let vm = TableVm {
        columns: vec![TableColumnVm::new(columns[0]), TableColumnVm::new(columns[1]).at_end()],
        rows: rows
            .map(|(label, value)| {
                TableRowVm::new(
                    label,
                    vec![CellVm::Text(label.to_owned()), CellVm::Numeric(value.to_owned())],
                )
            })
            .collect(),
    };
    let id = ui.make_persistent_id("value-table");
    table(ui, id, &vm, &mut Intents::default());
}

/// The rule under a table row.
pub fn table_rule(ui: &Ui, row: Rect) {
    let t = theme::tokens(ui.ctx());
    ui.painter().hline(
        row.x_range(),
        row.bottom() - stroke::BORDER / 2.0,
        Stroke::new(stroke::BORDER, t.border),
    );
}
