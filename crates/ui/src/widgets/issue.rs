//! A finding on a line of its own (`IssueVm`): led by its severity's icon, the program line it is
//! about, what is wrong and what to do about it, and the buttons that resolve it. Wherever a
//! check, a diagnostic or a rule reports something, it is drawn by this.

use egui::{Align, Layout, RectAlign, RichText, Sense, Ui, Vec2};
use openspindle_present::IssueVm;

use super::lucide::paint_lucide;
use super::{ButtonVariant, action_button, numeric_text, tooltip};
use crate::Intents;
use crate::theme::{self, icon, line, space};

/// `vm` as a line: the severity's icon (its name the tooltip), the program line when it has one,
/// the problem, its suggestion the line's tooltip; its button at the end, or several on a row of
/// their own under the problem, so that the problem keeps the line's width.
pub fn issue_line(ui: &mut Ui, vm: &IssueVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    let colour = t.severity(vm.severity);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = space::S1_5;
        let (mark, response) = ui.allocate_exact_size(Vec2::new(icon::MD, line::XS), Sense::hover());
        let at = egui::Rect::from_center_size(mark.center(), Vec2::splat(icon::MD));
        paint_lucide(ui.painter(), at, vm.severity.icon(), colour);
        tooltip(response, vm.severity.label(), RectAlign::TOP);
        if vm.actions.len() > 1 {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = space::S1;
                body(ui, vm);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S1;
                    for action in &vm.actions {
                        action_button(ui, action, ButtonVariant::Outline, out);
                    }
                });
            });
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = space::S1;
            for action in vm.actions.iter().rev() {
                action_button(ui, action, ButtonVariant::Outline, out);
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| body(ui, vm));
        });
    });
}

/// The program line the finding is about, when it has one, and the problem, its suggestion its
/// tooltip.
fn body(ui: &mut Ui, vm: &IssueVm) {
    let t = theme::tokens(ui.ctx());
    ui.spacing_mut().item_spacing.y = space::S0_5;
    if let Some(at) = &vm.line {
        ui.label(numeric_text(&at.label, theme::size::XS, t.muted_foreground));
    }
    let problem = sentence(ui, &vm.problem);
    if let Some(suggestion) = &vm.suggestion {
        problem.on_hover_text(suggestion);
    }
}

/// A sentence (small, muted, wrapping).
fn sentence(ui: &mut Ui, text: &str) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    ui.add(
        egui::Label::new(RichText::new(text).font(theme::regular(theme::size::XS)).color(t.muted_foreground))
            .wrap(),
    )
}
