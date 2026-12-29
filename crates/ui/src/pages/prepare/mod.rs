//! Prepare: the sidebar (setup tree, inspector) at the left, the viewer beside it.
//! Each part is drawn by its own file; this one lays out the page.

pub(super) mod arrange;
mod flow_bar;
mod flow_panel;
pub(super) mod inspector;
mod toolbar;
mod tree;

use egui::{CentralPanel, CursorIcon, Id, Rect, Sense, Ui, UiBuilder};
use openspindle_app::PanelId;
use openspindle_present::{PrepareVm, ShellVm, SidebarVm};

use crate::shell::panels::{self, CENTRAL_MIN, Drag, Side};
use crate::theme::space;
use crate::viewport::Viewports;
use crate::{Intents, ids, widgets};

/// The share of the sidebar's height the setup tree may take to begin with; the rule under it
/// drags it.
const TREE_SHARE: f32 = 0.5;
/// The least and most of the sidebar's height the tree may be dragged to.
const TREE_SHARE_RANGE: std::ops::RangeInclusive<f32> = 0.15..=0.85;
/// How far above and below the rule a press still grabs it.
const GRIP: f32 = space::S1;

pub fn show(
    ui: &mut Ui,
    vm: &PrepareVm,
    shell: &ShellVm,
    viewports: &mut Viewports,
    drag: &mut Option<Drag>,
    out: &mut Intents,
) {
    let panel = PanelId::PrepareSidebar;
    let wanted = panels::wanted(*drag, panel, shell.panel_widths.prepare_sidebar);
    let width = panels::fit(panel, wanted, ui.available_width() - CENTRAL_MIN);
    let rect = panels::show(ui, panel, Side::Left, width, |ui| sidebar(ui, &vm.sidebar, out));
    CentralPanel::no_frame().show(ui, |ui| {
        // An interactive flow's bar takes the top; the view and what is drawn over it sit below.
        let mut view = ui.max_rect();
        if let Some(flow) = &vm.flow {
            let (bar, rest) = view.split_top_bottom_at_y(view.top() + flow_bar::HEIGHT);
            flow_bar::show(ui, bar, &flow.bar, out);
            view = rest;
        }
        // The setup's tools (the toolbar, arranging and its keys) give way to a flow's panel.
        let tools = vm.flow.is_none();
        ui.scope_builder(UiBuilder::new().max_rect(view), |ui| {
            if tools {
                arrange::claim(ui.ctx(), &vm.arrange, &vm.viewport);
            }
            viewports.show(ui, &vm.viewport, out);
            if tools {
                toolbar::show(ui, vm.viewport.id, &vm.toolbar, out);
                arrange::show(ui, &vm.arrange, &vm.viewport, out);
            }
        });
        if let Some(flow) = &vm.flow {
            flow_panel::show(ui, vm.viewport.id, view, flow, out);
        }
    });
    panels::edge(ui, panel, Side::Left, rect, drag, out);
}

fn sidebar(ui: &mut Ui, vm: &SidebarVm, out: &mut Intents) {
    let height = ui.available_height();
    let share_id = Id::unique(ids::SIDEBAR).with("tree.share");
    let share = ui.data(|d| d.get_temp::<f32>(share_id)).unwrap_or(TREE_SHARE);
    tree::show(ui, &vm.tree, height * share, out);
    // The inspector's title bar right under the rule, which drags the split.
    ui.spacing_mut().item_spacing.y = 0.0;
    let rule = ui.cursor().top();
    widgets::separator(ui);
    let grip = Rect::from_x_y_ranges(ui.max_rect().x_range(), (rule - GRIP)..=(rule + GRIP));
    let response =
        ui.interact(grip, share_id.with("grip"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
    if response.dragged() && height > 0.0 {
        let next = (share + response.drag_delta().y / height)
            .clamp(*TREE_SHARE_RANGE.start(), *TREE_SHARE_RANGE.end());
        ui.data_mut(|d| d.insert_temp(share_id, next));
    }
    inspector::show(ui, &vm.inspector, out);
}
