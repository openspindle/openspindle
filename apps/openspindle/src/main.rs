//! OpenSpindle's desktop app: the composition root. It reads the command line, opens the log,
//! starts the tokio runtime, composes the services (`openspindle::compose`) and runs the egui
//! window on eframe's wgpu renderer.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]
// wgpu's types are deep: proving the UI's GPU state `Send` needs more than the default 128.
#![recursion_limit = "256"]

mod agents;
mod dialogs;
mod gpu;
mod logging;
#[cfg(target_os = "macos")]
mod menus;
#[cfg(target_os = "macos")]
mod notifications;
mod options;
#[cfg(target_os = "macos")]
mod titlebar;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use openspindle::compose::{self, ComposeOptions, Composed};
use openspindle::paths;
use openspindle_control::{AgentsHub, AgentsSetup};
use openspindle_host::diagnostics::{AppLog, DiagnosticsSettingsStore};
use openspindle_host::reports::{ErrorReports, ReportsConfig};

use crate::options::{Options, Parsed};

/// The runtime's worker threads (architecture §2); CPU-heavy work goes to its blocking pool.
const WORKERS: usize = 2;
/// The backstop at exit: how long blocking work still running gets to finish. Async tasks are
/// dropped at their next await; the core winds its own work down first (`window.rs`, on_exit).
const SHUTDOWN: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let options = match options::parse(std::env::args().skip(1)) {
        Parsed::Run(options) => options,
        Parsed::Help => {
            println!("{}", options::USAGE);
            return ExitCode::SUCCESS;
        }
        Parsed::Invalid(problem) => {
            eprintln!("openspindle: {problem}\n\n{}", options::USAGE);
            return ExitCode::from(2);
        }
    };

    let log = Arc::new(AppLog::default());
    logging::install(&log);
    logging::install_panic_hook(log.clone());

    let (user_data, origin) = match paths::user_data(options.user_data.clone()) {
        Ok(found) => found,
        Err(problem) => return fail(&format!("There is no data folder: {problem}"), false),
    };
    if let Err(error) = std::fs::create_dir_all(&user_data) {
        return fail(&format!("The data folder {} could not be made: {error}", user_data.display()), false);
    }
    let settings = Arc::new(DiagnosticsSettingsStore::new(&user_data));
    let logs = paths::logs(&user_data, origin);
    log.open(&logs, settings.get().log_level, cfg!(debug_assertions));
    let reports = install_reports(&user_data, settings.clone(), &log);

    log::info!(
        "OpenSpindle {} started on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    log::info!("Data in {} ({})", user_data.display(), origin.label());
    log::info!("Log in {}", logs.display());
    if reports.reporting() {
        log::info!("Error reports on: they go as the user lets them (Settings › Privacy)");
    } else {
        log::info!("Error reports off: this build has no SENTRY_DSN, so errors are only logged");
    }
    let assets = match paths::assets() {
        Ok(assets) => assets,
        Err(problem) => return fail(&format!("There is no assets folder: {problem}"), true),
    };
    log::info!("Assets in {}", assets.display());

    let code = run(&options, &user_data, assets, &reports, &log, &settings);
    log::info!("OpenSpindle quit");
    log::logger().flush();
    code
}

/// Error reports, from the moment the log is open. Their panic hook logs and reports each panic,
/// and offers it; it takes the place of the early one (logging.rs), so a panic is logged once.
/// The reports port (`HostReports`, compose.rs) listens to what it offers.
fn install_reports(
    user_data: &std::path::Path,
    settings: Arc<DiagnosticsSettingsStore>,
    log: &Arc<AppLog>,
) -> Arc<ErrorReports> {
    let config = ReportsConfig {
        // The build's DSN: not a secret. Without one, errors are only logged.
        dsn: option_env!("SENTRY_DSN").filter(|dsn| !dsn.is_empty()).map(str::to_owned),
        release: format!("openspindle@{}", env!("CARGO_PKG_VERSION")),
        environment: if cfg!(debug_assertions) { "development" } else { "production" }.into(),
        outbox: user_data.join("reports"),
    };
    let reports = ErrorReports::new(config, settings, log.clone());
    // Back to the default hook, which the reports' hook calls after its own.
    drop(std::panic::take_hook());
    reports.install();
    reports
}

/// A problem that stops the app: to the log (which keeps it until it opens) and to stderr unless
/// the open log already echoes it there (in development).
fn fail(problem: &str, log_open: bool) -> ExitCode {
    log::error!("{problem}");
    if !(log_open && cfg!(debug_assertions)) {
        eprintln!("openspindle: {problem}");
    }
    log::logger().flush();
    ExitCode::FAILURE
}

fn run(
    options: &Options,
    user_data: &std::path::Path,
    assets: PathBuf,
    reports: &Arc<ErrorReports>,
    log: &Arc<AppLog>,
    settings: &Arc<DiagnosticsSettingsStore>,
) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKERS)
        .thread_name("openspindle-worker")
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            log::error!("The runtime did not start: {error}");
            return ExitCode::FAILURE;
        }
    };

    let handle = runtime.handle().clone();
    // AI agents: the control channel's state, and installing in AI apps, with openspindle-mcp
    // beside this executable.
    let exe = std::env::current_exe().unwrap_or_default();
    let hub = Arc::new(AgentsHub::new(AgentsSetup::for_app(&exe, user_data)));
    let host = compose::Host {
        user_data: user_data.to_path_buf(),
        log: log.clone(),
        settings: settings.clone(),
        reports: reports.clone(),
    };
    // A controller that does not start stops the app.
    let composed = compose::services(&handle, ComposeOptions::app(assets, host, hub.clone()));
    let (composed, simulator) = match composed {
        Ok(composed) => composed,
        Err(problem) => {
            let code = fail(&problem, true);
            show_startup_error(&problem);
            runtime.shutdown_timeout(SHUTDOWN);
            return code;
        }
    };
    let control = window::ControlAt { hub, folder: user_data.to_path_buf(), developer: options.control };
    // A relative path is from the folder the app started in.
    let open = options.open.clone().map(|path| std::path::absolute(&path).unwrap_or(path));
    let result = eframe::run_native(
        "OpenSpindle",
        native_options(),
        Box::new(move |cc| {
            let Some(render_state) = cc.wgpu_render_state.as_ref() else {
                return Err("the window has no wgpu renderer".into());
            };
            gpu::log_uncaught_errors(render_state);
            log::info!("Window open on {}", gpu::describe(render_state));
            Ok(app(cc, handle, composed, control, open))
        }),
    );
    // The window has closed (on_exit has run): the simulator stops before the runtime goes.
    drop(simulator);
    runtime.shutdown_timeout(SHUTDOWN);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let problem = format!("The window could not open: {error}");
            let code = fail(&problem, true);
            show_startup_error(&problem);
            code
        }
    }
}

/// A problem that stops the app before its window opens, in a message box: a release build on
/// Windows has no console to print it to.
fn show_startup_error(problem: &str) {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("OpenSpindle could not start")
        .set_description(problem)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// The app's icon, as the bundle has it (`build/icon.png`).
const ICON: &[u8] = include_bytes!("../../../build/icon.png");

fn native_options() -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_title("OpenSpindle")
        .with_app_id("openspindle")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1000.0, 640.0])
        .with_drag_and_drop(true)
        // macOS: the content under a transparent title bar, its buttons in the header.
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    // The window's and the Dock's icon also where the app runs without its bundle.
    let viewport = match eframe::icon_data::from_png_bytes(ICON) {
        Ok(icon) => viewport.with_icon(std::sync::Arc::new(icon)),
        Err(error) => {
            log::warn!("the app's icon could not be read: {error}");
            viewport
        }
    };
    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        depth_buffer: gpu::FRAMEBUFFER.depth_bits,
        multisampling: gpu::FRAMEBUFFER.samples,
        wgpu_options: gpu::wgpu_options(),
        ..Default::default()
    }
}

fn app(
    cc: &eframe::CreationContext<'_>,
    runtime: tokio::runtime::Handle,
    composed: Composed,
    control: window::ControlAt,
    open: Option<PathBuf>,
) -> Box<dyn eframe::App> {
    Box::new(window::App::new(cc, runtime, composed, control, open))
}
