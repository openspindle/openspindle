//! The G-code Glossary: the codes of the machine's NC, what each does, and whether the machine
//! runs it.

use egui::text::LayoutJob;
use egui::{Align, Color32, FontId, Id, Layout, RectAlign, TextFormat, Ui, Vec2};
use openspindle_ports::GlossaryEntryOutline;
use openspindle_present::GlossaryVm;

use super::{body_scroll, header, just_opened};
use crate::theme::{line, space};
use crate::widgets::{self, muted, search_field};
use crate::{Intents, ids, theme};

/// The entries' text size.
const TEXT: f32 = theme::size::XS;

pub fn show(ui: &mut Ui, vm: &GlossaryVm, out: &mut Intents) {
    let id = Id::unique(ids::DIALOG).with("glossary");
    let query_id = id.with("search");
    if just_opened(ui) {
        ui.data_mut(|d| d.remove::<String>(query_id));
    }
    header(ui, vm.title, None);
    let query = ui.data(|d| d.get_temp::<String>(query_id)).unwrap_or_default();
    // The toolbar above the body, narrowed by `space::S3` like the body's gutter.
    let query = ui
        .scope(|ui| {
            ui.set_max_width(ui.available_width() - space::S3);
            search_field(ui, query_id.with("edit"), &query, vm.search_placeholder)
        })
        .inner
        .unwrap_or(query);
    ui.data_mut(|d| d.insert_temp(query_id, query.clone()));
    let query = query.trim();
    let shown: Vec<&GlossaryEntryOutline> =
        vm.entries.iter().filter(|entry| GlossaryVm::matches(entry, query)).collect();
    if shown.is_empty() {
        widgets::empty_vm(ui, &vm.no_match, out);
        return;
    }
    body_scroll(ui, id.with("list"), |ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        let mut group: Option<&str> = None;
        for entry in shown {
            if group != Some(entry.group.as_str()) {
                if group.is_some() {
                    // `space::S4` between groups.
                    ui.add_space(space::S4 - space::S2);
                }
                group = Some(entry.group.as_str());
                muted(ui, &entry.group);
            }
            ui.push_id(&entry.code, |ui| item(ui, vm, entry));
        }
    });
}

/// An entry, a rule under it: its code and name with what the machine does with it at the end,
/// what it does, then its words and its example as rows.
fn item(ui: &mut Ui, vm: &GlossaryVm, entry: &GlossaryEntryOutline) {
    let t = theme::tokens(ui.ctx());
    ui.spacing_mut().item_spacing.y = space::S1;
    let width = ui.available_width();
    let mono = theme::mono(TEXT);
    let mut title = LayoutJob::default();
    append(&mut title, &entry.code, mono.clone(), t.foreground);
    append(&mut title, "  ", theme::regular(TEXT), t.foreground);
    append(&mut title, &entry.name, theme::medium(TEXT), t.foreground);
    ui.allocate_ui_with_layout(Vec2::new(width, line::ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.label(title);
        if let Some(machine) = vm.machine_badge(entry) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::badge_vm_at(ui, &machine, RectAlign::LEFT);
            });
        }
    });
    widgets::muted_relaxed(ui, &entry.description);
    if !entry.words.is_empty() {
        value_row(ui, vm.words_label, &entry.words);
    }
    value_row(ui, vm.example_label, &entry.example);
    ui.add_space(space::S2);
    let rule = ui.available_rect_before_wrap();
    ui.painter().hline(rule.x_range(), rule.top(), egui::Stroke::new(theme::stroke::BORDER, t.border));
}

/// A label muted at the row's start, its value in mono at the end.
fn value_row(ui: &mut Ui, label: &str, value: &str) {
    let t = theme::tokens(ui.ctx());
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), line::ROW),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(egui::RichText::new(label).font(theme::regular(TEXT)).color(t.muted_foreground));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(value).font(theme::mono(TEXT)).color(t.foreground));
            });
        },
    );
}

fn append(job: &mut LayoutJob, text: &str, font_id: FontId, color: Color32) {
    job.append(
        text,
        0.0,
        TextFormat {
            font_id,
            color,
            valign: Align::Center,
            line_height: Some(line::XS_RELAXED),
            ..Default::default()
        },
    );
}
