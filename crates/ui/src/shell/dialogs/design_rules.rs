//! The rule results: what the selected setup and its program
//! break of the rules, each with its problem, its fixes (Apply where its rule makes the change),
//! and Show. The Prepare toolbar draws them in a card over the 3D view, with
//! its own close button; the Design rules dialog draws the same, the host drawing its close.

use egui::Ui;
use egui::text::LayoutJob;
use openspindle_present::{DesignRuleResultsVm, DesignRulesVm};

use crate::Intents;
use crate::theme::{self, space};
use crate::widgets::{self, empty_vm, item_row, muted};

pub fn show(ui: &mut Ui, vm: &DesignRulesVm, out: &mut Intents) {
    body(ui, vm, false, out);
}

/// The results: the header with Check Again and Close, the setup's name (and why there is nothing
/// to list), then each violation or that nothing breaks a rule.
pub(crate) fn results(ui: &mut Ui, vm: &DesignRuleResultsVm, out: &mut Intents) {
    body(ui, vm, true, out);
}

/// [`results`] as a card's (`card`), or a dialog's, whose close is the host's.
fn body(ui: &mut Ui, vm: &DesignRuleResultsVm, card: bool, out: &mut Intents) {
    ui.spacing_mut().item_spacing.y = space::S3;
    ui.vertical(|ui| {
        // The card header's parts, `space::S1` apart.
        ui.spacing_mut().item_spacing.y = space::S1;
        match card {
            true => widgets::card_header(ui, &vm.header.clone().with_close(vm.close.clone()), out),
            false => super::header_vm(ui, &vm.header, out),
        }
        if !vm.summary.is_empty() {
            muted(ui, &vm.summary);
        }
    });
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::S2;
        if let Some(empty) = &vm.empty {
            empty_vm(ui, empty, out);
        }
        for violation in &vm.violations {
            item_row(ui, violation, out);
        }
    });
}

/// "Problem: …" then "Suggested: …" under it, the labels medium.
pub(crate) fn problem_text(problem: &str, suggestion: &str, colour: egui::Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, "Problem: ", theme::medium(theme::size::XS), colour);
    append(&mut job, problem, theme::regular(theme::size::XS), colour);
    append(&mut job, "\nSuggested: ", theme::medium(theme::size::XS), colour);
    append(&mut job, suggestion, theme::regular(theme::size::XS), colour);
    job
}

/// `text` appended to `job` on relaxed lines.
fn append(job: &mut LayoutJob, text: &str, font: egui::FontId, colour: egui::Color32) {
    let format = egui::TextFormat {
        font_id: font,
        color: colour,
        line_height: Some(theme::line::XS_RELAXED),
        ..Default::default()
    };
    job.append(text, 0.0, format);
}
