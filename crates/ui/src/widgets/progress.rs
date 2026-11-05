//! A progress bar (a muted track, the done part primary), and one with its label and value (the
//! label medium at `size::XS`, the value at the end in the numeric face, muted).

use egui::{Align, Layout, Response, Sense, Ui, Vec2, WidgetInfo};
use openspindle_present::ProgressVm;

use super::reading::{ReadingLayout, reading_with};
use crate::theme::{self, line, space};

/// The track's height.
pub const TRACK: f32 = space::S1;

/// A bar `fraction` (0–1) done, the width of the row.
pub fn progress(ui: &mut Ui, fraction: f32) -> Response {
    let t = theme::tokens(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TRACK), Sense::hover());
    paint_progress(ui, rect, fraction, t.primary);
    response
}

/// Paints a track into `rect` with `fraction` (0–1) of it done in `done`.
pub fn paint_progress(ui: &Ui, rect: egui::Rect, fraction: f32, done: egui::Color32) {
    let t = theme::tokens(ui.ctx());
    ui.painter().rect_filled(rect, t.radius.md, t.muted);
    let part = rect.with_max_x(rect.left() + rect.width() * fraction.clamp(0.0, 1.0));
    ui.painter().rect_filled(part, t.radius.md, done);
}

/// A view model's bar, named by its label and read as its value, with its `start`
/// and `end` readings under it: the first at the bar's start, the second at its end.
pub fn progress_vm(ui: &mut Ui, vm: &ProgressVm) -> Response {
    let bar = progress(ui, vm.fraction);
    bar.widget_info(|| {
        let mut info = WidgetInfo::labeled(egui::Role::ProgressIndicator, ui.is_enabled(), &vm.label);
        info.value = Some(f64::from(vm.fraction));
        info
    });
    if vm.start.is_none() && vm.end.is_none() {
        return bar;
    }
    ui.add_space(space::S1);
    let size = Vec2::new(ui.available_width(), line::ROW);
    let ends = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        if let Some(start) = &vm.start {
            reading_with(ui, start, ReadingLayout::Inline);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(end) = &vm.end {
                reading_with(ui, end, ReadingLayout::Inline);
            }
        });
    });
    bar.union(ends.response)
}
