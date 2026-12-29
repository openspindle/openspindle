//! The Models dialog: the library's machines and fixtures, adding models; for a setup, adding its
//! fixtures.

use egui::{Align, Id, Layout, Ui};
use openspindle_present::ModelsVm;

use super::{body_scroll, title_row};
use crate::theme::space;
use crate::widgets::{self, ButtonVariant, action_button};
use crate::{Intents, ids};

/// How wide the category filter is at least.
const FILTER: f32 = 130.0;
/// Names the body's scroll area.
const BODY: &str = "models.body";

/// The body's least height, so the dialog keeps its size as the filter changes.
const BODY_LEAST: f32 = 360.0;

pub fn show(ui: &mut Ui, vm: &ModelsVm, out: &mut Intents) {
    title_row(ui, &vm.title);
    filters(ui, vm, out);
    body_scroll(ui, Id::unique(ids::DIALOG).with(BODY), |ui| {
        ui.set_min_height(BODY_LEAST);
        ui.spacing_mut().item_spacing.y = space::S4;
        if let Some(failures) = &vm.failures {
            widgets::alert_vm(ui, failures, out);
        }
        if let Some(error) = &vm.error {
            widgets::alert_vm(ui, error, out);
        }
        if let Some(loading) = &vm.loading {
            widgets::loading(ui, loading);
        } else if let Some(empty) = &vm.empty {
            widgets::empty_vm(ui, empty, out);
        }
        widgets::model_tiles(ui, &vm.models, out);
    });
}

/// The filters, with Add Models… at the end and the file being added beside it.
fn filters(ui: &mut Ui, vm: &ModelsVm, out: &mut Intents) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S3;
        widgets::action_select(
            ui,
            Id::unique(ids::DIALOG).with("models.filter"),
            None,
            &vm.filter,
            FILTER,
            out,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            action_button(ui, &vm.add, ButtonVariant::Outline, out);
            if let Some(progress) = &vm.progress {
                widgets::busy(ui, progress);
            }
        });
    });
}
