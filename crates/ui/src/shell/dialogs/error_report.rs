//! The error report dialog: the error, its Error ID with Copy, and Export Log, Open GitHub
//! Issue, Send Report (when the report waits for the user) and Close.

use std::time::Duration;

use egui::{Align, Id, Layout, RichText, Ui, Vec2};
use openspindle_present::ErrorReportVm;

use super::{footer, header_vm};
use crate::theme::line;
use crate::widgets::{ButtonSize, ButtonVariant, button_with};
use crate::{Intents, ids, theme};

/// How long Copy says "Copied".
const COPIED: Duration = Duration::from_secs(2);

pub fn show(ui: &mut Ui, vm: &ErrorReportVm, out: &mut Intents) {
    header_vm(ui, &vm.header, out);
    error_id(ui, vm);
    let mut actions = vec![&vm.download_log, &vm.open_issue];
    actions.extend(vm.send.as_ref());
    actions.push(&vm.close);
    footer(ui, &actions, ButtonVariant::Default, out);
}

/// The Error ID as a read-only row: its label muted at the start, the id in mono at the end,
/// then Copy.
fn error_id(ui: &mut Ui, vm: &ErrorReportVm) {
    let t = theme::tokens(ui.ctx());
    let copied_id = Id::unique(ids::DIALOG).with("error_report.copied");
    let now = ui.input(|i| i.time);
    let copied_at = ui.data(|d| d.get_temp::<f64>(copied_id)).filter(|at| now - at < COPIED.as_secs_f64());
    let label = match copied_at {
        Some(_) => vm.copied,
        None => vm.copy,
    };
    let row = Vec2::new(ui.available_width(), line::ROW.max(theme::CONTROL_HEIGHT));
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.label(
            RichText::new(vm.error_id_label).font(theme::regular(theme::size::XS)).color(t.muted_foreground),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button_with(ui, label, None, ButtonVariant::Ghost, ButtonSize::Xs).clicked() {
                ui.ctx().copy_text(vm.error_id.clone());
                ui.data_mut(|d| d.insert_temp(copied_id, now));
                ui.ctx().request_repaint_after(COPIED);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(&vm.error_id).font(theme::mono(theme::size::XS)).color(t.foreground),
                )
                .selectable(true),
            );
        });
    });
    if let Some(at) = copied_at {
        let left = (COPIED.as_secs_f64() - (now - at)).max(0.0);
        ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
    }
}
