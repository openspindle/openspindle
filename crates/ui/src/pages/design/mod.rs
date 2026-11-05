//! Design: a model's document. The sidebar (the model's tree, the inspector under it) at the
//! left, the model's 3D view beside it. Each part is drawn by its own file; this one lays out the
//! page.

mod inspector;
mod moving;

use egui::{CentralPanel, Ui};
use openspindle_app::PanelId;
use openspindle_present::{DesignVm, ShellVm};

use crate::shell::panels::{self, CENTRAL_MIN, Drag, Side};
use crate::viewport::Viewports;
use crate::{Intents, widgets};

/// The share of the sidebar's height the tree may take.
const TREE_SHARE: f32 = 0.45;

pub fn show(
    ui: &mut Ui,
    vm: &DesignVm,
    shell: &ShellVm,
    viewports: &mut Viewports,
    drag: &mut Option<Drag>,
    out: &mut Intents,
) {
    // The sidebar is the one the project's document has: its width is the user's, not the page's.
    let panel = PanelId::PrepareSidebar;
    let wanted = panels::wanted(*drag, panel, shell.panel_widths.prepare_sidebar);
    let width = panels::fit(panel, wanted, ui.available_width() - CENTRAL_MIN);
    let rect = panels::show(ui, panel, Side::Left, width, |ui| sidebar(ui, vm, out));
    CentralPanel::no_frame().show(ui, |ui| {
        moving::claim(ui.ctx(), &vm.moving, &vm.viewport);
        viewports.show(ui, &vm.viewport, out);
        moving::show(ui, &vm.moving, &vm.viewport, out);
    });
    panels::edge(ui, panel, Side::Left, rect, drag, out);
}

fn sidebar(ui: &mut Ui, vm: &DesignVm, out: &mut Intents) {
    let height = ui.available_height();
    let id = egui::Id::unique(crate::ids::TREE).with(vm.document);
    widgets::tree(ui, id, &vm.tree, height * TREE_SHARE, out);
    // The inspector's title bar right under the rule.
    ui.spacing_mut().item_spacing.y = 0.0;
    widgets::separator(ui);
    inspector::show(ui, vm, out);
}
