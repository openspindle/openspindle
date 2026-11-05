//! The height map review the run's pause shows. The tool change prompt is a dialog the host
//! draws (`shell/dialogs/tool_change.rs`).

use egui::{Align, Layout, Ui, Vec2};
use openspindle_present::HeightMapReviewVm;

use super::stages;
use crate::Intents;
use crate::theme;
use crate::widgets::{self, ButtonVariant, action_button};

/// The height map review: the map's facts and heights once it is read, else what the read is
/// doing; Read Height Map at the end.
pub(super) fn review(ui: &mut Ui, vm: &HeightMapReviewVm, out: &mut Intents) {
    if let Some(loading) = &vm.loading {
        widgets::loading(ui, loading);
    }
    if let Some(pending) = &vm.pending {
        widgets::empty_vm(ui, pending, out);
    }
    for alert in &vm.alerts {
        widgets::alert_vm(ui, alert, out);
    }
    if !vm.facts.is_empty() {
        widgets::facts(ui, &vm.facts);
    }
    if let Some(grid) = &vm.grid {
        stages::height_grid(ui, grid);
    }
    let row = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        action_button(ui, &vm.retry, ButtonVariant::Outline, out);
    });
}
