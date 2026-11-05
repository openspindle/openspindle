//! The composed app: the services, the `Core`, the presenter and the UI shell, in the one-way
//! loop of architecture §2.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use openspindle_app::{Clock, Command, Core, ProjectCmd, SystemClock, Waker};
use openspindle_control::AgentsHub;
use openspindle_pictures::Pictures;
use openspindle_present::Presenter;
use openspindle_ui::{Intents, UiShell, picture_looks};

use crate::agents::AgentsChannel;
use crate::dialogs::{self, DialogHost};
use openspindle::compose::Composed;

/// How long the core gets at exit to wind down its tasks (machine, saves) before the runtime goes.
const CORE_SHUTDOWN: Duration = Duration::from_secs(2);

/// The control channel's makings: the agents hub, the data folder its token file goes in, and
/// `--control[=PORT]`, which keeps it on for the run (0 for any free port).
pub struct ControlAt {
    pub hub: Arc<AgentsHub>,
    pub folder: PathBuf,
    pub developer: Option<u16>,
}

pub struct App {
    core: Core,
    /// The control channel agents connect to, as "Allow AI agents" or `--control` wants it.
    control: AgentsChannel,
    presenter: Presenter,
    shell: UiShell,
    intents: Intents,
    dialogs: DialogHost,
    /// The menu bar, on macOS (the window draws its own menus elsewhere, or if it failed).
    #[cfg(target_os = "macos")]
    menus: Option<crate::menus::NativeMenus>,
    /// The core's clock, also the presenter's: the one source of time.
    clock: Arc<dyn Clock>,
    #[cfg(target_os = "macos")]
    notifications: Arc<crate::notifications::MacNotifications>,
    #[cfg(target_os = "macos")]
    focused: bool,
}

impl App {
    /// The app on the composed services (`compose`), with the native file dialogs and Home's
    /// picture renderer on the window's device.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: tokio::runtime::Handle,
        composed: Composed,
        control: ControlAt,
        open: Option<PathBuf>,
    ) -> Self {
        let repaint = cc.egui_ctx.clone();
        let waker: Waker = Arc::new(move || repaint.request_repaint());
        let (rfd, dialogs) = dialogs::rfd_dialogs(composed.projects.file_kind(), waker.clone());
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        #[cfg(target_os = "macos")]
        let menus = crate::menus::NativeMenus::install(waker.clone());
        let control = AgentsChannel::new(
            control.hub,
            control.folder,
            control.developer,
            runtime.clone(),
            waker.clone(),
        );
        let gpu = cc.wgpu_render_state.clone().and_then(|render_state| {
            let target = crate::gpu::FRAMEBUFFER.target(&render_state)?;
            Some((render_state, target))
        });
        // Home's project pictures, drawn on the window's device.
        let pictures = gpu.as_ref().map(|(state, target)| openspindle_viewer::Gpu {
            device: state.device.clone(),
            queue: state.queue.clone(),
            target: *target,
        });
        #[cfg(target_os = "macos")]
        let notifications = Arc::new(crate::notifications::MacNotifications::new(waker.clone()));
        #[cfg(not(target_os = "macos"))]
        let notifications = Arc::new(openspindle_ports::host::NoNotifications);
        let services = composed.finish(
            Arc::new(rfd),
            Arc::new(Pictures::new(pictures, picture_looks())),
            notifications.clone(),
        );
        let mut core = Core::new(services, runtime, waker, clock.clone());
        // The project named on the command line, opened as the menu's Open does.
        if let Some(path) = open {
            log::info!("Opening {} at start", path.display());
            core.dispatch(Command::Project(ProjectCmd::Open(Some(path))));
        }
        // rfd's sheet holds the window on macOS: Stop is then only reachable in the menu bar.
        #[cfg(target_os = "macos")]
        core.set_dialogs_hide_stop(menus.is_none());
        #[cfg(not(target_os = "macos"))]
        core.set_dialogs_hide_stop(false);
        // A lost device stops the 3D views, which then say why.
        let lost = match cc.wgpu_render_state.as_ref() {
            Some(render_state) => crate::gpu::watch_device_lost(render_state, cc.egui_ctx.clone()),
            None => Arc::default(),
        };
        let shell = UiShell::new(&cc.egui_ctx, gpu, lost);
        #[cfg(target_os = "macos")]
        let shell = shell.with_native_menus(menus.is_some()).with_titlebar_inset(crate::titlebar::INSET);
        Self {
            core,
            control,
            presenter: Presenter::default(),
            shell,
            intents: Intents::default(),
            dialogs,
            #[cfg(target_os = "macos")]
            menus,
            clock,
            #[cfg(target_os = "macos")]
            notifications,
            #[cfg(target_os = "macos")]
            focused: cc.egui_ctx.input(|i| i.focused),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            let focused = ctx.input(|i| i.focused);
            if focused && !self.focused {
                self.notifications.refresh();
            }
            self.focused = focused;
            self.core.set_notification_permission(self.notifications.permission());
        }
        self.dialogs.show_asked();
        self.core.pump();
        // Menu clicks, also while a file dialog's sheet holds the window.
        #[cfg(target_os = "macos")]
        if let Some(menus) = &mut self.menus {
            self.core.dispatch_all(menus.take());
            menus.update(&self.core, ctx.egui_wants_keyboard_input());
        }
        // Starts or stops the channel as the setting wants, and answers agents' calls between
        // frames; it never blocks.
        if let Some(next) = self.control.frame(&mut self.core) {
            ctx.request_repaint_after(next);
        }
        if self.core.wants_animation() {
            ctx.request_repaint();
        }
    }

    /// Widgets draw from the view and only emit commands, which apply after they have drawn.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        crate::titlebar::place(f64::from(openspindle_ui::shell::header::HEIGHT));
        let view = self.presenter.view_at(self.core.state(), self.clock.now());
        self.shell.show(ui, &view, &mut self.intents);
        if !self.intents.is_empty() {
            self.core.dispatch_all(self.intents.take());
            // The next frame shows what the commands changed.
            ui.ctx().request_repaint();
        }
    }

    /// The core winds its tasks down, then the viewers' GPU resources go.
    fn on_exit(&mut self) {
        self.control.stop();
        self.core.shutdown(CORE_SHUTDOWN);
        self.shell.shutdown();
    }
}
