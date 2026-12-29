//! The Job page's details column (P03): the device card and the job toolbar on top, then the
//! setup it is about, the checklist before a job, the stages and the compiler's diagnostics,
//! with the checklist, stages and Save as anchor drawn by their own files.

use egui::{Frame, Id, Ui};
use openspindle_present::{JobDetailsVm, JobSummaryVm};

use super::super::device_card;
use super::{checklist, save_anchor, stages};
use crate::theme::{self, space};
use crate::widgets;
use crate::{Intents, ids};

/// The column's padding and the gap between its parts.
const PADDING: f32 = space::S3;

pub fn show(ui: &mut Ui, vm: &JobDetailsVm, out: &mut Intents) {
    // Padding around the device card, none under it.
    Frame::new().inner_margin(theme::pad_edges(PADDING, PADDING, PADDING, 0.0)).show(ui, |ui| {
        device_card(ui, Id::unique(ids::JOB_DETAILS).with("device"), &vm.device, out);
    });
    toolbar(ui, vm, out);
    widgets::separator(ui);
    let id = Id::unique(ids::JOB_DETAILS).with("scroll");
    widgets::inspector_panel(ui, id, &vm.summary.title, widgets::FIELD_GAP, |ui| {
        summary(ui, id, &vm.summary, out);
        crate::pages::device::diagnosis::show(ui, &vm.diagnosis, out);
        if let Some(checklist) = &vm.checklist {
            checklist::show(ui, checklist, out);
        }
        stages::show(ui, &vm.stages, out);
        if !vm.diagnostics.is_empty() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = space::S2;
                for diagnostic in vm.diagnostics.iter() {
                    widgets::issue_line(ui, diagnostic, out);
                }
            });
        }
        save_anchor::show(ui, &vm.save_anchor, out);
    });
}

/// The job toolbar: what the job waits for in the default look, what else it allows outlined.
fn toolbar(ui: &mut Ui, vm: &JobDetailsVm, out: &mut Intents) {
    let toolbar = &vm.toolbar;
    if toolbar.primary.is_none() && toolbar.secondary.is_empty() {
        return;
    }
    widgets::toolbar_frame(ui, |ui| {
        if let Some(primary) = &toolbar.primary {
            widgets::action_button(ui, primary, widgets::ButtonVariant::Default, out);
        }
        for action in &toolbar.secondary {
            widgets::action_button(ui, action, widgets::ButtonVariant::Outline, out);
        }
    });
}

/// What the panel is about, under its title: when the job started, and Skip First Tool Change
/// and the setup's Accessories before one.
fn summary(ui: &mut Ui, id: Id, vm: &JobSummaryVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    if let Some(description) = &vm.description {
        ui.label(widgets::numeric_text(description, theme::size::XS, t.muted_foreground));
    }
    if let Some(start) = &vm.start_line {
        widgets::field_vm(ui, id.with("start-line"), start, widgets::Control::Fill, out);
    }
    if let Some(keep) = &vm.keep_tool {
        widgets::check_field(ui, keep, out);
    }
    if let Some(accessories) = &vm.accessories {
        widgets::field_group(ui, id.with("accessories"), accessories, widgets::Control::Fill, out);
    }
}
