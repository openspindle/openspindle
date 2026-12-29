//! Job: the details at the left (device, Run/Pause/Stop, progress, faults), the viewer in the
//! middle with the timeline under it, and the program at the right (the G-code listing, the
//! console). Each part is drawn by its own file; this one lays out the page.

mod camera;
mod checklist;
mod console;
mod details;
mod listing;
mod overlays;
mod prompts;
pub(crate) mod save_anchor;
mod stages;
mod timeline;

use egui::{CentralPanel, Ui};
use openspindle_app::PanelId;
use openspindle_present::{JobVm, ShellVm};

use crate::Intents;
use crate::shell::panels::{self, CENTRAL_MIN, Drag, Side};
use crate::viewport::Viewports;

pub fn show(
    ui: &mut Ui,
    vm: &JobVm,
    shell: &ShellVm,
    viewports: &mut Viewports,
    drag: &mut Option<Drag>,
    out: &mut Intents,
) {
    let (left, right) = (PanelId::JobDetails, PanelId::JobProgram);
    let avail = ui.available_width();
    // The program column leaves the details column its least width.
    let left_min = *left.range().start();
    let right_width = panels::fit(
        right,
        panels::wanted(*drag, right, shell.panel_widths.job_program),
        avail - left_min - CENTRAL_MIN,
    );
    let left_width = panels::fit(
        left,
        panels::wanted(*drag, left, shell.panel_widths.job_details),
        avail - right_width - CENTRAL_MIN,
    );
    let left_rect = panels::show(ui, left, Side::Left, left_width, |ui| details::show(ui, &vm.details, out));
    let right_rect =
        panels::show(ui, right, Side::Right, right_width, |ui| listing::column(ui, &vm.program, out));
    CentralPanel::no_frame().show(ui, |ui| {
        let bar = timeline::show(ui, &vm.timeline, out);
        // The 3D view: what the timeline leaves above it.
        let view = ui.max_rect().with_max_y(bar.top().max(ui.max_rect().top()));
        viewports.show(ui, &vm.viewport, out);
        overlays::show(ui, view, &vm.overlays);
        camera::show(ui, &vm.camera, out);
    });
    panels::edge(ui, left, Side::Left, left_rect, drag, out);
    panels::edge(ui, right, Side::Right, right_rect, drag, out);
}
