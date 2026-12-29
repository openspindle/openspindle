//! The header (48 pt, a rule under it): the menus (unless the system's menu bar has them) and the page
//! tabs at the start (Home, the open documents, each closable, Job and Device), the job's badge,
//! the AI agents button, the approvals badge and Stop at the end.

use egui::{Align, Frame, Id, Layout, Panel, RectAlign, Sense, Ui};
use openspindle_present::{ApprovalsVm, IconId, JobIndicatorVm, MenuVm, ShellVm, Tone};

use crate::theme::space;
use crate::widgets::{self, ButtonVariant, MenuTrigger, action_button_below};
use crate::{Intents, ids, theme};

/// The header's height.
pub const HEIGHT: f32 = 48.0;
/// The padding at its ends.
const PADDING: f32 = space::S3;
/// What the header reports back to the shell.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeaderOut {
    /// Where its Stop is (the dialog host draws it again there, above a dialog's backdrop).
    pub stop: Option<egui::Rect>,
    /// The approvals badge was clicked: show or hide the card.
    pub toggle_approvals: bool,
}

/// How the header sits in the window: with the menus (unless the system's menu bar has them),
/// and room at its start for the window's own buttons where they are drawn over it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Chrome {
    pub menus: bool,
    pub inset: Option<f32>,
}

/// Draws the header in `chrome`; `approvals_open` shows the approvals badge pressed.
pub fn show(ui: &mut Ui, vm: &ShellVm, chrome: Chrome, approvals_open: bool, out: &mut Intents) -> HeaderOut {
    let t = theme::tokens(ui.ctx());
    let mut header = HeaderOut::default();
    let menus = chrome.menus;
    Panel::top(Id::unique(ids::HEADER))
        .resizable(false)
        .exact_size(HEIGHT)
        .frame(Frame::new().fill(t.background).inner_margin(theme::pad_xy(PADDING, 0.0)))
        .show(ui, |ui| {
            if chrome.inset.is_some() {
                drag_area(ui);
            }
            ui.horizontal_centered(|ui| {
                if let Some(inset) = chrome.inset {
                    // Its own margin is already at the start.
                    ui.add_space((inset - PADDING).max(0.0));
                }
                if menus {
                    ui.spacing_mut().item_spacing.x = space::S0_5;
                    for menu in &vm.menus {
                        menu_button(ui, menu, out);
                    }
                    ui.add_space(space::S3);
                }
                ui.spacing_mut().item_spacing.x = 0.0;
                for tab in &vm.tabs {
                    widgets::page_tab(ui, tab, out);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::S2;
                    header.stop =
                        Some(action_button_below(ui, &vm.stop, ButtonVariant::Destructive, out).rect);
                    if vm.approvals.count > 0 {
                        header.toggle_approvals = approvals_badge(ui, &vm.approvals, approvals_open);
                    }
                    widgets::action_icon(ui, Id::unique(ids::AGENTS), IconId::Bot, &vm.agents, out);
                    if let Some(job) = &vm.job {
                        job_indicator(ui, job, out);
                    }
                });
            });
        });
    header
}

/// The header's empty space as the window's title bar: dragging moves the window, a
/// double-click zooms it. Laid down first, so the header's controls take their own clicks.
fn drag_area(ui: &mut Ui) {
    let rect = ui.max_rect();
    let response = ui.interact(rect, Id::unique(ids::HEADER).with("drag"), Sense::click_and_drag());
    let ctx = ui.ctx();
    if response.double_clicked() {
        let zoomed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!zoomed));
    } else if response.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// A menu's title as a ghost button, its entries in a popup below it.
fn menu_button(ui: &mut Ui, menu: &MenuVm, out: &mut Intents) {
    let id = Id::unique(ids::MENU).with(menu.title);
    widgets::action_menu_button(
        ui,
        id,
        MenuTrigger::Label(menu.title),
        menu.title,
        &menu.entries,
        RectAlign::BOTTOM_START,
        out,
    );
}

/// The job's badge; a click opens the Job tab.
fn job_indicator(ui: &mut Ui, vm: &JobIndicatorVm, out: &mut Intents) {
    let response = ui
        .scope_builder(egui::UiBuilder::new().id_salt(ids::JOB_INDICATOR).sense(Sense::click()), |ui| {
            widgets::job_status(ui, &vm.status)
        })
        .response;
    if response.clicked() && vm.action.enabled() {
        out.extend(vm.action.commands().cloned());
    }
    // Below it: the header is the window's top.
    widgets::tooltip(response, vm.action.reason().unwrap_or(vm.title), RectAlign::BOTTOM_END);
}

/// The approvals badge ("2 requests"), pressed while the card is `open`; returns whether it was
/// clicked.
fn approvals_badge(ui: &mut Ui, vm: &ApprovalsVm, open: bool) -> bool {
    let mut badge = vm.badge.clone();
    if open {
        badge.tone = Tone::Secondary;
    }
    ui.scope_builder(egui::UiBuilder::new().id_salt(ids::APPROVALS).sense(Sense::click()), |ui| {
        widgets::badge_vm_at(ui, &badge, RectAlign::BOTTOM_END)
    })
    .response
    .clicked()
}
