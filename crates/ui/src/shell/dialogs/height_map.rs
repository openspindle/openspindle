//! The Height Map dialog: Clear and Retrieve, the compensation the machine applies, and the stored
//! map's facts and grid.

use egui::{Align, Id, Layout, Ui, Vec2};
use openspindle_present::HeightMapDialogVm;

use super::{body_scroll, header};
use crate::theme::{self, CONTROL_HEIGHT, space};
use crate::widgets::{self, ButtonVariant, action_button};
use crate::{Intents, ids};

/// Names the dialog's body; salted with the device's id.
const VIEW: &str = "height_map.view";

pub fn show(ui: &mut Ui, vm: &HeightMapDialogVm, out: &mut Intents) {
    header(ui, vm.title, None);
    let id = Id::unique(ids::DIALOG).with(VIEW).with(&vm.key);
    body_scroll(ui, id.with("body"), |ui| {
        ui.spacing_mut().item_spacing.y = space::S4;
        buttons(ui, vm, out);
        if let Some(compensation) = &vm.compensation {
            widgets::facts(ui, [compensation]);
        }
        if let Some(error) = &vm.error {
            widgets::error_text(ui, error);
        }
        match &vm.map {
            Err(empty) => {
                widgets::empty_vm(ui, empty, out);
            }
            Ok(grid) => {
                widgets::facts(ui, [&grid.grid, &grid.minimum, &grid.maximum, &grid.range]);
                widgets::height_grid(ui, id, &grid.heights, theme::tokens(ui.ctx()).popover);
            }
        }
    });
}

/// Clear and Retrieve at the end.
fn buttons(ui: &mut Ui, vm: &HeightMapDialogVm, out: &mut Intents) {
    let row = Vec2::new(ui.available_width(), CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        action_button(ui, &vm.retrieve, ButtonVariant::Default, out);
        action_button(ui, &vm.clear, ButtonVariant::Outline, out);
    });
}
