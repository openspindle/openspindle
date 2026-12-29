//! A reading: what leads it (an icon, or an axis' letter in its colour), its
//! label explained by its hint, its value in the numeric face and its unit muted. In a row as
//! tall as a line (the label at its start, the value at its end), stacked (the label over the
//! value), or inline (the lead and the value side by side); and a height map's facts.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Id, Label, Layout, RectAlign, Response, RichText, Sense, TextWrapMode, Ui, Vec2};
use openspindle_present::{ReadingLead, ReadingVm, ReadoutVm};

use super::axis::axis_label;
use super::hint::hint_label;
use super::lucide::lucide;
use super::numeric::{append_job, numeric_text};
use super::tooltip;
use crate::theme::{self, icon, line, space};

/// How a reading is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingLayout {
    /// A row as tall as a line: the lead and the label at its start, the value at its end
    /// A hint without a label shows beside the row, at its left.
    Row,
    /// The lead and the value side by side, as wide as they are. A hint without a
    /// label shows above its start.
    Inline,
    /// Readings only: this many to a row, each label (small) over its value (medium, at
    /// `size::SM`), as a height map's facts are.
    Columns(usize),
    /// Readings only: [`Inline`](Self::Inline) ones side by side, wrapping to the next line
    Wrap,
}

/// A reading row as tall as a line ([`ReadingLayout::Row`]), its label regular.
pub fn reading(ui: &mut Ui, vm: &ReadingVm) -> Response {
    reading_with(ui, vm, ReadingLayout::Row)
}

/// A reading laid out as `layout` says.
pub fn reading_with(ui: &mut Ui, vm: &ReadingVm, layout: ReadingLayout) -> Response {
    if matches!(layout, ReadingLayout::Columns(_) | ReadingLayout::Wrap) {
        return readings(ui, [vm], layout);
    }
    let parts = Parts {
        lead: vm.lead,
        label: &vm.label,
        value: &vm.value,
        unit: &vm.unit,
        hint: vm.hint.as_deref(),
        text: vm.text,
    };
    draw(ui, &parts, layout)
}

/// A reading's parts, borrowed.
struct Parts<'a> {
    lead: Option<ReadingLead>,
    label: &'a str,
    value: &'a str,
    unit: &'a str,
    hint: Option<&'a str>,
    /// A text value, which is cut short where the row has no room for it.
    text: bool,
}

fn draw(ui: &mut Ui, parts: &Parts<'_>, layout: ReadingLayout) -> Response {
    let response = match layout {
        ReadingLayout::Row => {
            let size = Vec2::new(ui.available_width(), line::ROW);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_height(line::ROW);
                // The value with its unit keeps its width and the label gives way. A text value
                // stops at the label column a field row gives its label, and past that it is cut
                // short; a number is always drawn whole.
                let job = value_job(ui, parts);
                let taken = ui.painter().layout_job(job.clone()).size().x;
                let total = ui.available_width();
                let room = match parts.text {
                    true => (total - label_width(ui, parts, total) - space::S1).max(0.0),
                    false => f32::INFINITY,
                };
                let label_room = (total - taken.min(room) - space::S1).max(0.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(label_room, line::ROW),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.shrink_clip_rect(ui.max_rect());
                        ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                        lead_and_label(ui, parts);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match taken <= room {
                    true => {
                        ui.add(Label::new(job).extend());
                    }
                    false => {
                        ui.set_max_width(room);
                        ui.add(Label::new(job).truncate());
                    }
                });
            })
            .response
        }
        ReadingLayout::Columns(_) | ReadingLayout::Wrap => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::S1;
                // A lead beside the label; a label alone keeps its own line's height.
                match parts.lead {
                    Some(_) => {
                        ui.horizontal(|ui| lead_and_label(ui, parts));
                    }
                    None => lead_and_label(ui, parts),
                }
                ui.add(Label::new(value_job(ui, parts)).extend());
            })
            .response
        }
        ReadingLayout::Inline => {
            ui.horizontal(|ui| {
                lead_and_label(ui, parts);
                ui.add(Label::new(value_job(ui, parts)).extend());
            })
            .response
        }
    };
    let response = response.interact(Sense::hover());
    match (parts.label.is_empty(), parts.hint, layout) {
        (true, Some(hint), ReadingLayout::Inline) => tooltip(response, hint, RectAlign::TOP_START),
        (true, Some(hint), _) => tooltip(response, hint, RectAlign::LEFT),
        _ => response,
    }
}

/// The room a row's lead and label keep from its value: what they need, at most the label column
/// a field row of `total` gives its label ([`super::label_column`]).
fn label_width(ui: &Ui, parts: &Parts<'_>, total: f32) -> f32 {
    let t = theme::tokens(ui.ctx());
    let label = match parts.label.is_empty() {
        true => 0.0,
        false => {
            let font = theme::regular(theme::size::XS);
            ui.painter().layout_no_wrap(parts.label.to_owned(), font, t.muted_foreground).size().x
        }
    };
    let lead = match parts.lead {
        Some(_) => icon::MD + space::S1_5,
        None => 0.0,
    };
    (lead + label).ceil().min(super::label_column(ui, &[parts.label], total))
}

/// The lead and the label (explained by its hint), `space::S1_5` apart.
fn lead_and_label(ui: &mut Ui, parts: &Parts<'_>) {
    let t = theme::tokens(ui.ctx());
    ui.spacing_mut().item_spacing.x = space::S1_5;
    match parts.lead {
        Some(ReadingLead::Icon(lead)) => {
            lucide(ui, lead, icon::MD, t.muted_foreground);
        }
        Some(ReadingLead::Axis(axis)) => {
            axis_label(ui, axis);
        }
        None => {}
    }
    if !parts.label.is_empty() {
        hint_label(ui, parts.label, theme::regular(theme::size::XS), t.muted_foreground, parts.hint);
    }
}

/// The value in the numeric face and its unit muted after it, one run that never breaks.
fn value_job(ui: &Ui, parts: &Parts<'_>) -> LayoutJob {
    let t = theme::tokens(ui.ctx());
    let mut job = numeric_text(parts.value, theme::size::XS, t.foreground);
    if !parts.unit.is_empty() {
        let unit = TextFormat {
            font_id: theme::regular(theme::size::XS),
            color: t.muted_foreground,
            valign: Align::Center,
            ..Default::default()
        };
        job.append(parts.unit, space::S1, unit);
    }
    job
}

/// Facts to a row.
const FACT_COLUMNS: usize = 4;

/// A height map's labelled values, four to a row: see [`readings`].
pub fn facts<'a>(ui: &mut Ui, facts: impl IntoIterator<Item = &'a ReadingVm>) {
    readings(ui, facts, ReadingLayout::Columns(FACT_COLUMNS));
}

/// `items` laid out as `layout` says: one under the other for a row, stacked or inline reading,
/// in columns (each label over its value, led by its
/// axis' letter when it has one, `space::S4` apart), or side by side wrapping.
pub fn readings<'a>(
    ui: &mut Ui,
    items: impl IntoIterator<Item = &'a ReadingVm>,
    layout: ReadingLayout,
) -> Response {
    let items: Vec<&ReadingVm> = items.into_iter().collect();
    match layout {
        ReadingLayout::Columns(columns) => columns_of(ui, &items, columns.max(1)),
        ReadingLayout::Wrap => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(space::S4, space::S1);
                for item in &items {
                    reading_with(ui, item, ReadingLayout::Inline);
                }
            })
            .response
        }
        layout => {
            ui.vertical(|ui| {
                for item in &items {
                    reading_with(ui, item, layout);
                }
            })
            .response
        }
    }
}

fn columns_of(ui: &mut Ui, facts: &[&ReadingVm], columns: usize) -> Response {
    let t = theme::tokens(ui.ctx());
    // A value never breaks: the columns are as few as the widest value needs.
    let widest =
        facts.iter().map(|fact| ui.painter().layout_job(fact_job(fact, &t)).size().x).fold(0.0_f32, f32::max);
    let columns = (1..=columns.max(1))
        .rev()
        .find(|&n| widest <= (ui.available_width() - (n - 1) as f32 * space::S4) / n as f32)
        .unwrap_or(1);
    let gaps = (columns - 1) as f32 * space::S4;
    let column = ((ui.available_width() - gaps) / columns as f32).max(0.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S4;
        for row in facts.chunks(columns) {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = space::S4;
                for fact in row {
                    ui.allocate_ui_with_layout(Vec2::new(column, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(column);
                        ui.spacing_mut().item_spacing.y = space::S1;
                        let label = RichText::new(&fact.label)
                            .font(theme::regular(theme::size::CAPTION))
                            .color(t.muted_foreground);
                        ui.add(Label::new(label).wrap());
                        ui.add(Label::new(fact_job(fact, &t)).extend());
                    });
                }
            });
        }
    })
    .response
}

/// A fact's axis letter, value and unit, one run.
fn fact_job(fact: &ReadingVm, t: &theme::Tokens) -> LayoutJob {
    let mut job = LayoutJob::default();
    if let Some(ReadingLead::Axis(axis)) = fact.lead {
        let letter = super::axis::axis_letter(axis);
        job.append(letter, 0.0, format(theme::medium(theme::size::SM), t.axis(axis)));
    }
    // `space::S1` after the letter.
    let gap = match job.sections.is_empty() {
        true => 0.0,
        false => space::S1,
    };
    // The unit after the value, in its run (`0.21 mm`).
    let text = match fact.unit.is_empty() {
        true => fact.value.clone(),
        false => format!("{} {}", fact.value, fact.unit),
    };
    append_job(&mut job, &medium_numeric(&text, theme::size::SM, t.foreground), gap);
    job
}

fn format(font_id: egui::FontId, color: Color32) -> egui::TextFormat {
    egui::TextFormat { font_id, color, valign: Align::Center, ..Default::default() }
}

/// The numerals in the numeral font, the words medium.
pub(crate) fn medium_numeric(text: &str, size: f32, colour: Color32) -> LayoutJob {
    let mut job = numeric_text(text, size, colour);
    for section in &mut job.sections {
        if section.format.font_id.family != theme::mono(size).family {
            section.format.font_id = theme::medium(size);
        }
    }
    job
}

/// How large a readout tile's value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadoutSize {
    /// `size::DRO_LG` text with `space::S3` by `space::S2` padding: the Device page's.
    Lg,
    /// `size::DRO_SM` text with `space::S2` padding: a narrow panel's, three in a row.
    Sm,
}

impl ReadoutSize {
    fn text(self) -> f32 {
        match self {
            Self::Lg => theme::size::DRO_LG,
            Self::Sm => theme::size::DRO_SM,
        }
    }

    fn pad(self) -> Vec2 {
        match self {
            Self::Lg => Vec2::new(space::S3, space::S2),
            Self::Sm => Vec2::new(space::S2, space::S2),
        }
    }
}

/// A tile's gap between its lines, and the least gap between a label and its value.
const TILE_GAP: f32 = space::S1;
const LABEL_GAP: f32 = space::S2;
/// How much of the muted fill a hovered tile shows.
const TILE_HOVER: f32 = 0.7;

/// The width `vm`'s tile needs at `size`, its padding included: its value beside its letter and
/// label, and its rows' labels beside their values.
pub fn readout_width(ui: &Ui, vm: &ReadoutVm, size: ReadoutSize) -> f32 {
    let t = theme::tokens(ui.ctx());
    let painter = ui.painter();
    let label = |text: &str| {
        painter.layout_no_wrap(text.to_owned(), theme::regular(theme::size::XS), t.muted_foreground).size().x
    };
    let value = |text: &str, size: f32| painter.layout_job(numeric_text(text, size, t.foreground)).size().x;
    let letter = match vm.reading.lead {
        Some(ReadingLead::Axis(axis)) => {
            painter
                .layout_no_wrap(
                    super::axis::axis_letter(axis).to_owned(),
                    theme::medium(size.text()),
                    t.foreground,
                )
                .size()
                .x
                + LABEL_GAP
        }
        Some(ReadingLead::Icon(_)) => icon::MD + LABEL_GAP,
        None => 0.0,
    };
    let top = letter + label(&vm.reading.label) + LABEL_GAP + value(&shown(&vm.reading), size.text());
    let rows = vm
        .rows
        .iter()
        .map(|row| label(&row.label) + LABEL_GAP + value(&shown(row), theme::size::XS))
        .fold(0.0_f32, f32::max);
    top.max(rows) + 2.0 * size.pad().x
}

/// A readout tile (a DRO) named `id`, as wide as `ui`: the value large at its end, led by its axis'
/// letter or icon and named by its label, and its `rows` under it, smaller (Machine, Work Offset),
/// each explained by its hint. The response is the tile's click.
pub fn readout_tile(ui: &mut Ui, id: Id, vm: &ReadoutVm, size: ReadoutSize) -> Response {
    let t = theme::tokens(ui.ctx());
    let (text, pad) = (size.text(), size.pad());
    let count = vm.rows.len() as f32;
    let small = count * line::XS + (count - 1.0).max(0.0) * TILE_GAP;
    let rows_height = match vm.rows.is_empty() {
        true => 0.0,
        false => TILE_GAP + small,
    };
    let height = 2.0 * pad.y + line::DRO + rows_height;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let tile = ui.interact(rect, id, Sense::click());
    let name = match vm.reading.lead {
        Some(ReadingLead::Axis(axis)) => format!("{} {}", vm.reading.label, super::axis::axis_letter(axis)),
        _ => vm.reading.label.clone(),
    };
    tile.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let fill = match tile.hovered() {
        true => theme::over(t.card, t.muted, TILE_HOVER),
        false => t.muted,
    };
    ui.painter().rect_filled(rect, t.radius.lg, fill);

    let inner = rect.shrink2(pad);
    let top = egui::Rect::from_min_size(inner.min, Vec2::new(inner.width(), line::DRO));
    let painter = ui.painter();
    let mut x = top.left();
    match vm.reading.lead {
        Some(ReadingLead::Axis(axis)) => {
            let letter = painter.layout_no_wrap(
                super::axis::axis_letter(axis).to_owned(),
                theme::medium(text),
                t.axis(axis),
            );
            painter.galley(
                egui::pos2(x, top.center().y - letter.size().y / 2.0),
                letter.clone(),
                t.axis(axis),
            );
            x += letter.size().x + LABEL_GAP;
        }
        Some(ReadingLead::Icon(lead)) => {
            let at = egui::Rect::from_center_size(
                egui::pos2(x + icon::MD / 2.0, top.center().y),
                Vec2::splat(icon::MD),
            );
            super::lucide::paint_lucide(painter, at, lead, t.muted_foreground);
            x += icon::MD + LABEL_GAP;
        }
        None => {}
    }
    let label =
        painter.layout_no_wrap(vm.reading.label.clone(), theme::regular(theme::size::XS), t.muted_foreground);
    painter.galley(egui::pos2(x, top.center().y - label.size().y / 2.0), label, t.muted_foreground);
    let value = painter.layout_job(numeric_text(&shown(&vm.reading), text, t.foreground));
    let at = top.right_center() - Vec2::new(value.size().x, value.size().y / 2.0);
    painter.galley(at, value, t.foreground);

    for (n, row) in vm.rows.iter().enumerate() {
        let y = top.bottom() + TILE_GAP + n as f32 * (line::XS + TILE_GAP);
        let at = egui::Rect::from_min_size(egui::pos2(inner.left(), y), Vec2::new(inner.width(), line::XS));
        let painter = ui.painter();
        painter.text(
            at.left_center(),
            egui::Align2::LEFT_CENTER,
            &row.label,
            theme::regular(theme::size::XS),
            t.muted_foreground,
        );
        let value = painter.layout_job(numeric_text(&shown(row), theme::size::XS, t.muted_foreground));
        painter.galley(
            at.right_center() - Vec2::new(value.size().x, value.size().y / 2.0),
            value,
            t.muted_foreground,
        );
        if let Some(hint) = &row.hint {
            let hover = ui.interact(at, id.with(("row", n)), Sense::hover());
            super::hint_tooltip(hover, hint, RectAlign::TOP);
        }
    }
    tile
}

/// A reading's value with its unit after it.
fn shown(reading: &ReadingVm) -> String {
    match reading.unit.is_empty() {
        true => reading.value.clone(),
        false => format!("{} {}", reading.value, reading.unit),
    }
}
