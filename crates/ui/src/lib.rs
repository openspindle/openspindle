//! The egui shell, pages, panels, widgets, theme and the 3D viewport widget.
//!
//! The root owns one [`UiShell`]: it installs the fonts and the theme, draws the window from the
//! app's view models each frame and collects what the user asked for in [`Intents`]. Widgets read
//! view models and emit commands; they never change app state.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]
#![recursion_limit = "256"]

mod ids;
mod intents;
mod pages;
pub mod shell;
pub mod theme;
mod viewport;
mod widgets;

use egui::{CentralPanel, Context, Theme, Ui, ViewportCommand};
use openspindle_app::ViewportId;
use openspindle_ports::ThemeMode;
use openspindle_present::{AppView, PageVm, ShellVm};

pub use intents::Intents;
pub use openspindle_viewer::GpuTarget;
pub use viewport::{Viewports, picture_looks};

/// The window's UI.
pub struct UiShell {
    viewports: Viewports,
    /// The theme applied last, and whether the window follows the system's.
    applied: Option<(Theme, bool)>,
    /// The system's theme as last reported to the app.
    system: Option<Theme>,
    /// The window title set last.
    title: String,
    /// A side panel's edge being dragged (its width is emitted on release).
    drag: Option<shell::panels::Drag>,
    /// Whether the approvals card shows, and the request it showed last (a new one opens it).
    approvals_open: bool,
    approval_seen: Option<openspindle_app::ApprovalId>,
    /// When the request on show appeared (egui's input time): Approve arms a little after it.
    approval_shown_at: f64,
    /// The app shows the menus in the system's menu bar: the header has none.
    native_menus: bool,
    /// What the header leaves at its start for the window's own buttons, pt: the macOS stoplight
    /// buttons drawn over it. None where the system draws its title bar.
    titlebar_inset: Option<f32>,
    /// The app's requests for attention answered so far (`ShellVm::attention`).
    attention: u64,
}

impl UiShell {
    /// Installs the fonts and the theme, and starts the 3D viewer on `gpu`: eframe's
    /// `CreationContext::wgpu_render_state` and the render pass it draws in (the root's
    /// framebuffer settings). Without it, the 3D views say why they cannot draw. Once `lost` holds
    /// a reason (the root's device-lost callback sets it), they say the 3D view stopped, and why.
    pub fn new(
        ctx: &Context,
        gpu: Option<(egui_wgpu::RenderState, openspindle_viewer::GpuTarget)>,
        lost: std::sync::Arc<std::sync::OnceLock<String>>,
    ) -> Self {
        theme::install_fonts(ctx);
        // A press that moves at most this far is a click (the viewer's tolerance).
        ctx.options_mut(|o| o.input_options.max_click_dist = viewport::CLICK_TOLERANCE);
        let mut shell = Self {
            viewports: Viewports::new(gpu, lost),
            applied: None,
            system: None,
            title: String::new(),
            drag: None,
            approvals_open: false,
            approval_seen: None,
            approval_shown_at: 0.0,
            native_menus: false,
            titlebar_inset: None,
            attention: 0,
        };
        shell.apply_theme(ctx, ThemeMode::System);
        shell
    }

    /// Whether the menus are in the system's menu bar (macOS): the header then draws none.
    pub fn with_native_menus(mut self, native: bool) -> Self {
        self.native_menus = native;
        self
    }

    /// The window's content runs under its title bar (macOS), its buttons over the header's
    /// start: the header leaves `inset` pt for them, and dragging its empty space moves the
    /// window, a double-click zooms it.
    pub fn with_titlebar_inset(mut self, inset: f32) -> Self {
        self.titlebar_inset = Some(inset);
        self
    }

    /// Draws the window from `view`; what the user asks for goes into `out`.
    pub fn show(&mut self, ui: &mut Ui, view: &AppView, out: &mut Intents) {
        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx, view.shell.theme);
        self.report_system_theme(&ctx, &view.shell, out);
        self.set_title(&ctx, view);
        self.ask_attention(&ctx, view);
        close_window(&ctx, &view.shell, out);
        shell::shortcuts::handle(&ctx, &view.shell, out);
        shell::drop::show(&ctx, view, out);
        if let Some(after) = view.repaint_after {
            ctx.request_repaint_after(after);
        }
        let current = view.shell.approvals.current.as_ref().map(|a| a.id);
        if current != self.approval_seen {
            // A new request opens the card.
            if current.is_some() {
                self.approvals_open = true;
            }
            self.approval_seen = current;
            self.approval_shown_at = ctx.input(|i| i.time);
        }
        let chrome = shell::header::Chrome { menus: !self.native_menus, inset: self.titlebar_inset };
        let header = shell::header::show(ui, &view.shell, chrome, self.approvals_open, out);
        if header.toggle_approvals {
            self.approvals_open = !self.approvals_open;
        }
        let background = egui::Frame::new().fill(theme::tokens(&ctx).background);
        CentralPanel::no_frame().frame(background).show(ui, |ui| match &view.page {
            PageVm::Home(vm) => pages::home::show(ui, vm, out),
            PageVm::Prepare(vm) => {
                pages::prepare::show(ui, vm, &view.shell, &mut self.viewports, &mut self.drag, out)
            }
            PageVm::Job(vm) => {
                pages::job::show(ui, vm, &view.shell, &mut self.viewports, &mut self.drag, out)
            }
            PageVm::Device(vm) => pages::device::show(ui, vm, out),
            PageVm::Loading(vm) => pages::loading(ui, vm),
            PageVm::Design(vm) => {
                pages::design::show(ui, vm, &view.shell, &mut self.viewports, &mut self.drag, out)
            }
        });
        let open: Vec<ViewportId> = view.shell.tabs.iter().filter_map(|tab| tab.page.viewport()).collect();
        self.viewports.keep_only(&open);
        let stop = header.stop.map(|rect| (&view.shell.stop, rect));
        shell::dialogs::show(&ctx, view.dialog.as_ref(), stop, out);
        shell::notices::show(&ctx, &view.notices, out);
        let armed_at = self.approval_shown_at + shell::approvals::READ_TIME;
        shell::approvals::show(&ctx, &view.shell.approvals, self.approvals_open, armed_at, out);
    }

    /// Drops the 3D viewer and what it holds on the GPU (eframe's `on_exit`).
    pub fn shutdown(&mut self) {
        self.viewports.shutdown();
    }

    /// Applies the theme `mode` picks (the system's for System) when it is not the one applied last.
    fn apply_theme(&mut self, ctx: &Context, mode: ThemeMode) {
        let theme = match mode {
            ThemeMode::Light => Theme::Light,
            ThemeMode::Dark => Theme::Dark,
            ThemeMode::System => ctx.system_theme().unwrap_or(Theme::Light),
        };
        let follow = mode == ThemeMode::System;
        if self.applied != Some((theme, follow)) {
            theme::apply_following(ctx, theme, follow);
            self.applied = Some((theme, follow));
        }
    }

    /// Tells the app the system's theme when it changes: only egui knows it, and the app needs
    /// it for Color mode System.
    fn report_system_theme(&mut self, ctx: &Context, shell: &ShellVm, out: &mut Intents) {
        let system = ctx.system_theme();
        if system.is_some() && system != self.system {
            self.system = system;
            out.push(shell.system_theme(system == Some(Theme::Dark)));
        }
    }

    /// Brings the window forward and bounces the Dock icon each time the app asks for the user
    /// (a send from Autodesk Fusion).
    fn ask_attention(&mut self, ctx: &Context, view: &AppView) {
        if view.shell.attention > self.attention {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        self.attention = view.shell.attention;
    }

    /// The window's title: the project's, marked while it has unsaved changes.
    fn set_title(&mut self, ctx: &Context, view: &AppView) {
        let title = match view.shell.dirty {
            true => format!("{} •", view.shell.title),
            false => view.shell.title.clone(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// Closes the window once the app approved it; a close the system asks for (the window's close
/// button, the Dock's Quit) waits while the app asks about unsaved changes and a running job, as
/// the Quit menu item does.
fn close_window(ctx: &Context, shell: &ShellVm, out: &mut Intents) {
    if shell.close_approved {
        ctx.send_viewport_cmd(ViewportCommand::Close);
        return;
    }
    if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        out.push(shell.request_close());
    }
}
