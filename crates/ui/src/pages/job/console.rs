//! The machine console: its header with Clear, what was sent and
//! received with its local times, wrapped, and a command line to send the machine.
//!
//! Lines wrap, so rows differ in height: each row's height is measured once per width and kept
//! by its sequence, and only the rows in view are laid out each frame.

use std::collections::HashMap;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Id, Key, Layout, Rect, RichText, ScrollArea, TextEdit, Ui, UiBuilder, Vec2};
use openspindle_ports::ConsoleTone;
use openspindle_present::{ConsoleLineVm, ConsoleVm, IconId};

use crate::theme::{self, CONTROL_HEIGHT, ControlSize, line, space, stroke};
use crate::widgets::{self, ButtonVariant, numeric_text, submit_icon};
use crate::{Intents, ids};

/// The header's padding around its row, and its height.
const HEADER_PAD: f32 = space::S2;
const HEADER: f32 = CONTROL_HEIGHT + 2.0 * HEADER_PAD;
/// The command line's padding around its input, and its height.
const COMMAND_PAD: f32 = space::S2;
const COMMAND: f32 = CONTROL_HEIGHT + 2.0 * COMMAND_PAD;
/// A text line's height, a row's padding above and below and the log's.
const LINE: f32 = line::XS;
const ROW_PAD: f32 = space::S0_5;
const LOG_PAD: f32 = space::S1;
/// The row's side padding, the gap between its parts and the mark's width.
const SIDE: f32 = space::S3;
const GAP: f32 = space::S2;
const MARK: f32 = space::S3;
/// Send, inside the field's end (`InputGroupAddon align="inline-end"`, an `icon-xs` button).
const SEND: ControlSize = ControlSize::Xs;

pub fn show(ui: &mut Ui, vm: &ConsoleVm, out: &mut Intents) {
    let height = ui.available_height();
    ui.spacing_mut().item_spacing.y = 0.0;
    header(ui, vm, out);
    widgets::separator(ui);
    let log_height = (height - HEADER - COMMAND - 2.0 * stroke::BORDER).max(LINE + 2.0 * ROW_PAD);
    region(ui, log_height, Layout::top_down(Align::Min), |ui| log(ui, vm, out));
    widgets::separator(ui);
    command(ui, vm, out);
}

/// A band of the column, `height` tall, the whole width.
fn region(ui: &mut Ui, height: f32, layout: Layout, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), height), layout, |ui| {
        ui.set_min_size(Vec2::new(ui.available_width(), height));
        add(ui);
    });
}

/// The header: the title and Clear, padded.
fn header(ui: &mut Ui, vm: &ConsoleVm, out: &mut Intents) {
    region(ui, HEADER, Layout::top_down(Align::Min), |ui| {
        egui::Frame::new().inner_margin(theme::pad_xy(SIDE, HEADER_PAD)).show(ui, |ui| {
            widgets::section_header(ui, &vm.header, out);
        });
    });
}

/// The rows' heights at one width, by sequence, and where each shown row starts.
#[derive(Clone, Default)]
struct Rows {
    width: f32,
    heights: HashMap<u64, f32>,
    /// The entries the tops are for, held so a new list never takes the old one's address.
    entries: Option<Arc<Vec<ConsoleLineVm>>>,
    /// Each row's top, then the end of the last.
    tops: Vec<f32>,
}

fn log(ui: &mut Ui, vm: &ConsoleVm, out: &mut Intents) {
    if vm.entries.is_empty() {
        widgets::empty_vm(ui, &vm.empty, out);
        return;
    }
    let area_id = Id::unique(ids::CONSOLE);
    ScrollArea::vertical().id_salt(area_id).auto_shrink([false, false]).stick_to_bottom(true).show_viewport(
        ui,
        |ui, viewport| {
            let width = ui.available_width();
            let layout_id = area_id.with("rows");
            let mut layout = ui.data(|d| d.get_temp::<Arc<Rows>>(layout_id)).unwrap_or_default();
            let same = layout.entries.as_ref().is_some_and(|entries| Arc::ptr_eq(entries, &vm.entries));
            if layout.width != width || !same {
                layout = Arc::new(measure(ui, &vm.entries, width, &layout));
                ui.data_mut(|d| d.insert_temp(layout_id, Arc::clone(&layout)));
            }
            let total = layout.tops.last().copied().unwrap_or(0.0) + 2.0 * LOG_PAD;
            let (whole, _) = ui.allocate_exact_size(Vec2::new(width, total), egui::Sense::hover());
            // Padding around the rows.
            let origin = whole.min + Vec2::new(0.0, LOG_PAD);
            let first = layout.tops.partition_point(|&top| top < viewport.min.y - LOG_PAD).saturating_sub(1);
            for (index, entry) in vm.entries.iter().enumerate().skip(first) {
                let (Some(&top), Some(&bottom)) = (layout.tops.get(index), layout.tops.get(index + 1)) else {
                    break;
                };
                if top > viewport.max.y {
                    break;
                }
                let rect = Rect::from_min_max(
                    origin + Vec2::new(0.0, top),
                    egui::pos2(whole.right(), origin.y + bottom),
                );
                row(ui, entry, rect);
            }
        },
    );
}

/// The rows' tops for `entries` at `width`, measuring only the rows `previous` has not.
fn measure(ui: &Ui, entries: &Arc<Vec<ConsoleLineVm>>, width: f32, previous: &Rows) -> Rows {
    let t = theme::tokens(ui.ctx());
    // Only the rows still shown are kept; a new width measures every row again.
    let known = (previous.width == width).then_some(&previous.heights);
    let mut heights = HashMap::with_capacity(entries.len());
    let mut tops = Vec::with_capacity(entries.len() + 1);
    let mut y = 0.0;
    for entry in entries.iter() {
        tops.push(y);
        let height = match known.and_then(|known| known.get(&entry.sequence)) {
            Some(&height) => height,
            None => {
                let (time, text) = jobs(entry, &t, text_width(ui, entry, width));
                let time = ui.painter().layout_job(time).size().y;
                let text = ui.painter().layout_job(text).size().y;
                time.max(text).max(LINE) + 2.0 * ROW_PAD
            }
        };
        heights.insert(entry.sequence, height);
        y += height;
    }
    tops.push(y);
    Rows { width, heights, entries: Some(Arc::clone(entries)), tops }
}

/// How wide `entry`'s text may run in a row `width` wide.
fn text_width(ui: &Ui, entry: &ConsoleLineVm, width: f32) -> f32 {
    let t = theme::tokens(ui.ctx());
    let time = ui.painter().layout_job(numeric_text(&entry.time, theme::size::XS, t.muted_foreground));
    (width - 2.0 * SIDE - time.size().x - MARK - 2.0 * GAP).max(MARK)
}

/// The row's time and text, the text wrapped at `wrap`.
fn jobs(entry: &ConsoleLineVm, t: &theme::Tokens, wrap: f32) -> (LayoutJob, LayoutJob) {
    let colour = match entry.tone {
        ConsoleTone::Plain => t.foreground,
        ConsoleTone::Quiet => t.muted_foreground,
        ConsoleTone::Failure => t.destructive,
    };
    let mut time = numeric_text(&entry.time, theme::size::XS, t.muted_foreground);
    for section in &mut time.sections {
        section.format.line_height = Some(LINE);
    }
    let mut text = LayoutJob::single_section(
        entry.text.clone(),
        TextFormat {
            font_id: theme::mono(theme::size::XS),
            color: colour,
            line_height: Some(LINE),
            ..Default::default()
        },
    );
    text.wrap.max_width = wrap;
    (time, text)
}

fn row(ui: &mut Ui, entry: &ConsoleLineVm, rect: Rect) {
    let t = theme::tokens(ui.ctx());
    let inner = rect.shrink2(Vec2::new(SIDE, ROW_PAD));
    let wrap = text_width(ui, entry, rect.width());
    let (time, text) = jobs(entry, &t, wrap);
    let time = ui.painter().layout_job(time);
    let time_rect = Rect::from_min_size(inner.min, Vec2::new(time.size().x, LINE));
    ui.painter().galley(time_rect.min, time, Color32::PLACEHOLDER);
    let mark_rect =
        Rect::from_min_size(egui::pos2(time_rect.right() + GAP, inner.top()), Vec2::new(MARK, LINE));
    let mark = ui.painter().layout_no_wrap(
        entry.mark.to_owned(),
        theme::regular(theme::size::XS),
        t.muted_foreground,
    );
    ui.painter().galley(mark_rect.center() - mark.size() / 2.0, mark, t.muted_foreground);
    let text_rect = Rect::from_min_max(egui::pos2(mark_rect.right() + GAP, inner.top()), inner.max);
    ui.scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)), |ui| {
        ui.add(egui::Label::new(text).wrap().selectable(true));
    });
}

/// The command line: a line to send the machine as typed, and Send.
fn command(ui: &mut Ui, vm: &ConsoleVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), COMMAND), egui::Sense::hover());
    let field = rect.shrink(COMMAND_PAD);
    let edit_id = Id::unique(ids::CONSOLE).with("line");
    let mut text = ui.data(|d| d.get_temp::<String>(edit_id)).unwrap_or_default();
    // The send button sits inside the field's end, the text clear of it.
    let button_size = SEND.height();
    let button = Rect::from_center_size(
        egui::pos2(field.right() - space::S1 - button_size / 2.0, field.center().y),
        Vec2::splat(button_size),
    );
    let text_end = space::S1 + button_size + space::S1_5;
    let output = ui.put(
        field,
        TextEdit::singleline(&mut text)
            .id(edit_id.with("edit"))
            .font(theme::mono(theme::size::XS))
            .text_color(t.foreground)
            .hint_text(
                RichText::new(vm.placeholder).font(theme::mono(theme::size::XS)).color(t.muted_foreground),
            )
            .margin(theme::pad_edges(space::S2, text_end, 0.0, 0.0))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width()),
    );
    let entered = output.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let sent = ui
        .scope_builder(UiBuilder::new().max_rect(button), |ui| {
            let style = (ButtonVariant::Ghost, SEND);
            submit_icon(ui, IconId::SendHorizontal, &vm.send, &text, style, entered, out)
        })
        .inner;
    if sent.sent {
        text.clear();
    }
    if entered {
        output.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(edit_id, text));
}
