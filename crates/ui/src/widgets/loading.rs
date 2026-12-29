//! Work under way, drawn where its result will show: [`loading`] fills a place that waits for it
//! (a dialog's body, a panel, the page) with a spinner over what it is doing; [`busy`] says it in
//! a line beside what stays usable meanwhile; [`load_vm`] draws what a place shows of what comes
//! in the background: the work, why it failed, or what came. A control whose own work is under
//! way leads its label with a spinner itself (`ActionVm::pending`).

use egui::{Align, Layout, Ui, Vec2};
use openspindle_present::{LoadVm, LoadingFill, LoadingVm};

use super::alert::alert_vm;
use super::lucide::lucide_spinner;
use super::text::muted;
use crate::Intents;
use crate::theme::{self, icon, space};

/// The least height a waiting place keeps, so a dialog does not jump when what came fills it.
const LOADING_HEIGHT: f32 = 160.0;

/// `vm` filling the place that waits for it: a spinner over what it is doing, centred, or a third of the
/// way down the page for [`LoadingFill::Page`].
pub fn loading(ui: &mut Ui, vm: &LoadingVm) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let height = match vm.fill {
        LoadingFill::Place => LOADING_HEIGHT,
        LoadingFill::Page => ui.available_height().max(LOADING_HEIGHT),
    };
    let size = Vec2::new(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Center), |ui| {
        ui.set_min_size(size);
        let top = match vm.fill {
            LoadingFill::Place => space::S6,
            LoadingFill::Page => (height / 3.0).max(space::S6),
        };
        ui.add_space(top);
        ui.spacing_mut().item_spacing.y = space::S3;
        lucide_spinner(ui, icon::LG, t.muted_foreground);
        muted(ui, &vm.label);
    })
    .response
}

/// `vm` in a line: a small spinner, then what it is doing, muted.
pub fn busy(ui: &mut Ui, vm: &LoadingVm) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S2;
        lucide_spinner(ui, icon::MD, t.muted_foreground);
        muted(ui, &vm.label);
    })
    .response
}

/// What a place shows of `vm`: [`loading`] while it comes, a destructive alert when it could
/// not be had, else what came, drawn by `ready`.
pub fn load_vm<T, R>(
    ui: &mut Ui,
    vm: &LoadVm<T>,
    out: &mut Intents,
    ready: impl FnOnce(&mut Ui, &T, &mut Intents) -> R,
) -> Option<R> {
    match vm {
        LoadVm::Loading(loading_vm) => {
            loading(ui, loading_vm);
            None
        }
        LoadVm::Failed(alert) => {
            alert_vm(ui, alert, out);
            None
        }
        LoadVm::Ready(value) => Some(ready(ui, value, out)),
    }
}
