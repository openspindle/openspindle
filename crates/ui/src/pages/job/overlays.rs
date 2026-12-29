//! The machine's status (P26), as a small card over the Job view's bottom right.

use egui::{Area, Id, Order, Rect, Ui, Vec2};
use openspindle_present::{JobOverlaysVm, MachineStatusVm};

use crate::ids;
use crate::theme::{OVERLAY_INSET, space};
use crate::widgets::{self, CardSize};

/// A card's width.
const WIDTH: f32 = 112.0;

/// Draws the card at the bottom right of `view`, the 3D view (`absolute right-4 bottom-4`).
pub fn show(ui: &mut Ui, view: Rect, vm: &JobOverlaysVm) {
    let Some(status) = &vm.status else { return };
    let at = view.right_bottom() - Vec2::splat(OVERLAY_INSET);
    let area = Area::new(Id::unique(ids::CENTRAL).with("job.overlays"))
        .order(Order::Middle)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(at)
        .constrain_to(view);
    widgets::overlay_card(ui.ctx(), area, CardSize::Small, Some(WIDTH), |ui| status_card(ui, status));
}

/// The card's rows, `space::S1` apart.
fn status_card(ui: &mut Ui, vm: &MachineStatusVm) {
    ui.spacing_mut().item_spacing.y = space::S1;
    widgets::reading(ui, &vm.temperature);
    widgets::reading(ui, &vm.speed);
    widgets::reading(ui, &vm.vacuum);
    widgets::reading(ui, &vm.air);
    widgets::reading(ui, &vm.feed);
}
