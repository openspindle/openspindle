//! The run stages, with each operation's results: one card per stage; the stage the job is in
//! shows its prompt or progress inside its card.

use egui::{Label, Ui};
use openspindle_present::{HeightGridVm, JobStagesVm, OperationSettingsVm, StageProgressVm, StageVm};

use super::prompts;
use crate::Intents;
use crate::theme::{self, space};
use crate::widgets::{self, CardSize, ReadingLayout};

pub fn show(ui: &mut Ui, vm: &JobStagesVm, out: &mut Intents) {
    if vm.stages.is_empty() {
        return;
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        for stage in &vm.stages {
            ui.push_id(&stage.key, |ui| card(ui, stage, out));
        }
    });
}

/// A stage's card: its header, then what it shows.
fn card(ui: &mut Ui, vm: &StageVm, out: &mut Intents) {
    ui.scope(|ui| {
        widgets::card(ui, CardSize::Small, |ui| {
            ui.set_width(ui.available_width());
            widgets::card_header(ui, &vm.header, out);
            if let Some(description) = &vm.description {
                let t = theme::tokens(ui.ctx());
                ui.add(Label::new(widgets::rich_text(ui, description, t.muted_foreground)).wrap());
            }
            if let Some(transfer) = &vm.transfer {
                widgets::progress_vm(ui, transfer);
            }
            if let Some(progress) = &vm.progress {
                progress_details(ui, progress);
            }
            if let Some(tool) = &vm.tool {
                widgets::tool_card(ui, tool, out);
            }
            if !vm.tool_details.is_empty() {
                widgets::facts(ui, &vm.tool_details);
            }
            if let Some(settings) = &vm.settings {
                settings_row(ui, settings);
            }
            if !vm.facts.is_empty() {
                widgets::facts(ui, &vm.facts);
            }
            if let Some(verdict) = &vm.verdict {
                widgets::badge_vm(ui, verdict);
            }
            if let Some(grid) = &vm.grid {
                height_grid(ui, grid);
            }
            if let Some(review) = &vm.review {
                prompts::review(ui, review, out);
            }
            for alert in &vm.alerts {
                widgets::alert_vm(ui, alert, out);
            }
        });
    });
}

/// A height map's grid in a card.
pub(super) fn height_grid(ui: &mut Ui, vm: &HeightGridVm) {
    let t = theme::tokens(ui.ctx());
    widgets::height_grid(ui, ui.make_persistent_id("heights"), vm, t.card);
}

/// Where the job is: its progress with the line and the time it has played under it, and its
/// position.
fn progress_details(ui: &mut Ui, vm: &StageProgressVm) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        widgets::progress_vm(ui, &vm.bar);
        if let Some(position) = &vm.position {
            widgets::muted(ui, position);
        }
    });
}

/// What the operation sets the machine to, each value after its status-card icon, named on
/// hover.
fn settings_row(ui: &mut Ui, vm: &OperationSettingsVm) {
    let settings = [&vm.spindle, &vm.vacuum, &vm.spindle_air, &vm.feed].into_iter().flatten();
    widgets::readings(ui, settings, ReadingLayout::Wrap);
}
