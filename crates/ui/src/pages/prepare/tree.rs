//! The setup tree: the tree every tree is (`widgets::tree`: its search, the project with its
//! Setups, each setup's models, stock, operations and Coordinates), Add Program while there is no
//! setup, and the selection bar under it.

use egui::{Id, Ui};
use openspindle_present::{SelectionBarVm, SetupTreeVm};

use crate::theme::space;
use crate::widgets::{self, ButtonSize, ButtonVariant};
use crate::{Intents, ids, theme};

/// The tree, its rows scrolling within `max_height`, then Add Program and the selection bar.
pub fn show(ui: &mut Ui, vm: &SetupTreeVm, max_height: f32, out: &mut Intents) {
    widgets::tree(ui, Id::unique(ids::TREE), &vm.tree, max_height, out);
    widgets::stack(ui, |ui| {
        if let Some(add) = &vm.add_program {
            egui::Frame::new().inner_margin(theme::pad_edges(space::S2, space::S2, 0.0, space::S3)).show(
                ui,
                |ui| {
                    let width = ui.available_width();
                    widgets::action_button_sized(
                        ui,
                        add,
                        ButtonVariant::Outline,
                        ButtonSize::Default,
                        width,
                        out,
                    );
                },
            );
        }
        if let Some(bar) = &vm.selection_bar {
            selection_bar(ui, bar, out);
        }
    });
}

/// "2 selected", Group and Clear.
fn selection_bar(ui: &mut Ui, vm: &SelectionBarVm, out: &mut Intents) {
    let t = theme::tokens(ui.ctx());
    widgets::separator(ui);
    egui::Frame::new().inner_margin(theme::pad_xy(space::S4, space::S2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(widgets::numeric_text(&vm.count, theme::size::XS, t.muted_foreground));
            widgets::action_button_sized(ui, &vm.group, ButtonVariant::Outline, ButtonSize::Xs, 0.0, out);
            widgets::action_button_sized(ui, &vm.clear, ButtonVariant::Ghost, ButtonSize::Xs, 0.0, out);
        });
    });
}
