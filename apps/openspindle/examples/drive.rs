//! The app on its composition (`openspindle::compose`, as the window's), kept apart in a
//! scratch data folder removed at quit, driven by a script so a run can be checked without
//! anyone at the window:
//!
//! `W6_STEPS="wait 60; shot /tmp/a.ppm; click 120 24; wait 20; key Escape; theme dark; quit"`
//!
//! - `wait N`: N frames; `sleep S`: S seconds
//! - `click X Y`, `dclick X Y`, `rclick X Y`: a click at points X, Y (window coordinates)
//! - `move X Y`: the pointer to X, Y; `drag X0 Y0 X1 Y1`: a left drag between them;
//!   `rdrag X0 Y0 X1 Y1`: a right drag (pans a 3D view)
//! - `scroll DX DY`: a mouse wheel of DX, DY points at the pointer (`move` there first);
//!   negative DY scrolls down
//! - `spin N`: an orbit of N frames, its frame rate logged
//! - `key NAME`, `key cmd+NAME`: a key press (egui's key names), with ⌘ (Ctrl) held
//! - `type TEXT`: text typed into the focused field
//! - `theme light|dark|system`: the theme command, as Settings sends it
//! - `loglevel info|debug`: the log level, as Settings sends it (Debug shows the 3D views'
//!   lighting button)
//! - `agent jog X 10`, `agent run`, `agent stop`: a command from an automation client
//! - `open PATH`: opens a project, as the root does with a file given at start
//! - `save PATH`: saves the project to PATH (a scratch file), as Save As… saves it there
//! - `model PATH`: a STEP file (a scratch copy) added to the models store, as the Models dialog's Add
//!   models… adds one
//! - `tag ID`: model ID tagged Fixture, as the Models dialog's Use as fixture tags it
//! - `drop PATH [PATH…]`: files dropped on the window, as the system hands them over (only the
//!   repo's resources or scratch files, never someone's documents)
//! - `report TEXT`: an error offered for reporting, with TEXT as its message (its notice, then
//!   the error report dialog)
//! - `shot PATH`: the window's pixels as a PPM
//! - `quit`
//!
//! The project domain and the machine controller run as in the app; what it keeps (preferences,
//! the last device, settings, error reports, Home's pictures, pcb2gcode's setting, the AI
//! agents' stand-ins) is kept in the scratch folder unless a variable below names another.
//! With `W6_SIMULATOR=<data folder>` (where its simulator.json goes; the server is found beside
//! the assets) and `OPENSPINDLE_SIMULATOR_PORT` both set, it also runs the built-in simulator as
//! the app does, on that port; it refuses 2222, 2223 and 2241 and then runs none, as it does
//! without them.
//! With `W6_MODELS=<scratch folder>` the Models library, the tool and stock libraries and the
//! device profiles are kept there; otherwise in openspindle-drive-models in the system's
//! temporary folder, never the app's data folder.
//! With `W6_LOG=debug` debug records go to stderr too; otherwise info and up.
//! With `W6_AGENTS=<scratch folder>` the AI agents' hub keeps its stand-in openspindle-mcp and
//! Claude Desktop config folder there (never the user's own). Claude Code is disabled (its
//! Install is unavailable).
//! Autodesk Fusion's add-ins folder is a stand-in, `Autodesk Fusion 360/API/AddIns` in the scratch
//! folder, or in `W6_FUSION_ADDINS=<scratch folder>` to keep it past the run: the Fusion dialog's
//! Install puts the add-in there, never in the user's own Fusion.
//! With `W6_PICTURES=<scratch folder>` Home's pictures are kept there, past the run.
//! With `W6_FUSION_PORTS=<bridge>,<discovery>` Fusion's add-in is looked for at those loopback
//! ports, a stand-in's; 38764 and 38765, the real add-in's, are refused and then there is no
//! Fusion. Without it there is no Fusion: the real add-in's ports are the user's own app's.
//! With `W6_PCB=<scratch folder>` pcb2gcode's setting is kept there; PCB operations convert with
//! the installed pcb2gcode and KiCad boards are plotted with the installed KiCad either way.
//! The window opens without taking focus; with `W6_POS=X,Y` its top-left corner goes to those
//! points of the desktop, and `W6_ZOOM=Z` shrinks the window and egui's zoom alike, so the app
//! still lays out at 1440x900 points (and the script's points stay the same) on a smaller
//! display. `eval "$(rust-egui/drive-pos.sh)"` sets both for a second display.
//!
//! The commands each frame dispatches are logged (not the camera's or the hover's).

// wgpu's types are deep: proving the UI's GPU state `Send` needs more than the default 128.
#![recursion_limit = "256"]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::{egui, egui_wgpu};
use openspindle::compose::{self, ComposeOptions, Fusion, Simulator, SimulatorGuard};
use openspindle_adapters::host::NoDialogs;
use openspindle_app::{Command, Core, ShellCmd, SystemClock, Waker};
use openspindle_host::reports::{ErrorReports, ErrorSummary, MainError};
use openspindle_ports::ThemeMode;
use openspindle_ports::host::{DiagnosticsPatch, LogLevel, NoNotifications};
use openspindle_present::Presenter;
use openspindle_ui::{Intents, UiShell};

struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

#[derive(Debug, Clone)]
enum Step {
    Wait(u32),
    /// Seconds, then the time they end once the step starts.
    Sleep(f64),
    SleepUntil(std::time::Instant),
    Click(egui::Pos2, egui::PointerButton, u8),
    Move(egui::Pos2),
    /// A mouse wheel at the pointer, points.
    Scroll(egui::Vec2),
    /// A primary drag from one point to another, in ten moves.
    Drag(egui::Pos2, egui::Pos2, egui::PointerButton),
    /// An orbit of N frames over the view's middle, timed (the frame rate is logged).
    Spin(u32),
    Key(egui::Key, egui::Modifiers),
    Type(String),
    Theme(ThemeMode),
    LogLevel(LogLevel),
    Shot(String),
    /// A command an automation client sends (it waits for the user's approval).
    Agent(Command),
    Open(PathBuf),
    /// Saves the project to this file.
    Save(PathBuf),
    /// An error offered for reporting, with this message.
    Report(String),
    Drop(Vec<PathBuf>),

    /// A GLB added to the models store.
    Model(PathBuf),
    /// A model tagged Fixture.
    Tag(String),
    Quit,
}

/// `jog X 10` (mm, at 25 %), `run`, `stop`: the command an agent asks for.
fn agent(rest: &str) -> Option<Command> {
    use openspindle_app::MachineCmd;
    use openspindle_ports::{Axis, MachineCommand};
    let words: Vec<&str> = rest.split_whitespace().collect();
    match words.as_slice() {
        ["jog", axis, distance] => {
            let axis = match *axis {
                "X" => Axis::X,
                "Y" => Axis::Y,
                "Z" => Axis::Z,
                _ => return None,
            };
            let distance = distance.parse().ok()?;
            Some(Command::Machine(MachineCmd::Command(MachineCommand::Jog {
                axis,
                distance,
                speed_scale: 0.25,
            })))
        }
        ["run"] => Some(Command::Machine(MachineCmd::Run)),
        ["stop"] => Some(Command::Machine(MachineCmd::Stop)),
        _ => None,
    }
}

fn parse(script: &str) -> VecDeque<Step> {
    let mut steps = VecDeque::new();
    for part in script.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (word, rest) = part.split_once(' ').unwrap_or((part, ""));
        let xy = || {
            let mut n = rest.split_whitespace().filter_map(|v| v.parse::<f32>().ok());
            Some(egui::pos2(n.next()?, n.next()?))
        };
        let step = match word {
            "wait" => rest.trim().parse().ok().map(Step::Wait),
            "sleep" => rest.trim().parse().ok().map(Step::Sleep),
            "click" => xy().map(|p| Step::Click(p, egui::PointerButton::Primary, 1)),
            "dclick" => xy().map(|p| Step::Click(p, egui::PointerButton::Primary, 2)),
            "rclick" => xy().map(|p| Step::Click(p, egui::PointerButton::Secondary, 1)),
            "move" => xy().map(Step::Move),
            "scroll" => xy().map(|p| Step::Scroll(p.to_vec2())),
            "spin" => rest.trim().parse().ok().map(Step::Spin),
            "drag" | "rdrag" => {
                let button = match word {
                    "rdrag" => egui::PointerButton::Secondary,
                    _ => egui::PointerButton::Primary,
                };
                let n: Vec<f32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
                match n.as_slice() {
                    [x0, y0, x1, y1] => Some(Step::Drag(egui::pos2(*x0, *y0), egui::pos2(*x1, *y1), button)),
                    _ => None,
                }
            }
            "key" => {
                let (command, name) = match rest.trim().strip_prefix("cmd+") {
                    Some(name) => (true, name),
                    None => (false, rest.trim()),
                };
                let modifiers = egui::Modifiers {
                    command,
                    mac_cmd: command && cfg!(target_os = "macos"),
                    ..egui::Modifiers::NONE
                };
                egui::Key::from_name(name).map(|key| Step::Key(key, modifiers))
            }
            "type" => Some(Step::Type(rest.to_owned())),
            "theme" => match rest.trim() {
                "light" => Some(Step::Theme(ThemeMode::Light)),
                "dark" => Some(Step::Theme(ThemeMode::Dark)),
                _ => Some(Step::Theme(ThemeMode::System)),
            },
            "loglevel" => match rest.trim() {
                "debug" => Some(Step::LogLevel(LogLevel::Debug)),
                _ => Some(Step::LogLevel(LogLevel::Info)),
            },
            "shot" => Some(Step::Shot(rest.trim().to_owned())),
            "agent" => agent(rest).map(Step::Agent),
            "open" => Some(Step::Open(PathBuf::from(rest.trim()))),
            "save" => Some(Step::Save(PathBuf::from(rest.trim()))),
            "drop" => Some(Step::Drop(rest.split_whitespace().map(PathBuf::from).collect())),

            "model" => Some(Step::Model(PathBuf::from(rest.trim()))),
            "tag" => Some(Step::Tag(rest.trim().to_owned())),
            "report" => Some(Step::Report(rest.trim().to_owned())),
            "quit" => Some(Step::Quit),
            _ => None,
        };
        match step {
            Some(step) => steps.push_back(step),
            None => log::warn!("Skipped the step {part:?}"),
        }
    }
    steps
}

/// A file the `drop` step drops, as the native integration hands one over.
#[derive(Debug)]
struct DroppedPath(PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

struct Drive {
    core: Core,
    presenter: Presenter,
    shell: UiShell,
    intents: Intents,
    /// The host's error reports, for the `report` step.
    reports: Arc<ErrorReports>,
    /// Held so the simulator, if the run has one, stops once the core has.
    _simulator: SimulatorGuard,
    steps: VecDeque<Step>,
    /// Events for the coming frames (a click is a press, then a release a frame later).
    queued: VecDeque<Vec<egui::Event>>,
    /// A screenshot is on its way.
    shooting: Arc<AtomicBool>,
    pending: Vec<Command>,
    /// A timed orbit under way: when it began and over how many frames.
    spin: Option<(std::time::Instant, u32)>,
    /// Files to drop on the window in the next frame.
    drops: Vec<egui::DroppedFileHandle>,
}

impl Drive {
    fn advance(&mut self, ctx: &egui::Context) {
        if self.queued.is_empty()
            && let Some((began, frames)) = self.spin.take()
        {
            let seconds = began.elapsed().as_secs_f64();
            log::info!(
                "Orbit: {frames} frames in {seconds:.2} s, {:.0} frames/s",
                f64::from(frames) / seconds
            );
        }
        if self.shooting.load(Ordering::SeqCst) || !self.queued.is_empty() {
            return;
        }
        let Some(step) = self.steps.pop_front() else { return };
        match step {
            Step::Wait(0) => {}
            Step::Wait(n) => self.steps.push_front(Step::Wait(n - 1)),
            Step::Sleep(seconds) => {
                let until = std::time::Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
                self.steps.push_front(Step::SleepUntil(until));
            }
            Step::SleepUntil(until) => {
                if std::time::Instant::now() < until {
                    self.steps.push_front(Step::SleepUntil(until));
                }
            }
            Step::Click(pos, button, count) => {
                let modifiers = egui::Modifiers::NONE;
                // Each event carries the pointer to `pos` again, so a real pointer moving over the
                // window in between does not turn the click into a drag elsewhere.
                let moved = egui::Event::PointerMoved(pos);
                let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers };
                self.queued.push_back(vec![moved.clone()]);
                for _ in 0..count {
                    self.queued.push_back(vec![moved.clone(), press(true)]);
                    self.queued.push_back(vec![moved.clone(), press(false)]);
                }
            }
            Step::Move(pos) => self.queued.push_back(vec![egui::Event::PointerMoved(pos)]),
            Step::Scroll(delta) => self.queued.push_back(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::default(),
            }]),
            Step::Spin(frames) => {
                let button = egui::PointerButton::Primary;
                let modifiers = egui::Modifiers::NONE;
                let press = |pos, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers };
                let from = egui::pos2(900.0, 400.0);
                self.queued.push_back(vec![egui::Event::PointerMoved(from), press(from, true)]);
                for i in 1..=frames {
                    let at =
                        from + egui::vec2(((i as f32) * 0.2).sin() * 150.0, ((i as f32) * 0.13).cos() * 60.0);
                    self.queued.push_back(vec![egui::Event::PointerMoved(at)]);
                }
                self.queued.push_back(vec![press(from, false)]);
                self.spin = Some((std::time::Instant::now(), frames + 2));
            }
            Step::Drag(from, to, button) => {
                let modifiers = egui::Modifiers::NONE;
                let press = |pos, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers };
                self.queued.push_back(vec![egui::Event::PointerMoved(from)]);
                self.queued.push_back(vec![egui::Event::PointerMoved(from), press(from, true)]);
                for i in 1..=10 {
                    let at = from + (to - from) * (i as f32 / 10.0);
                    self.queued.push_back(vec![egui::Event::PointerMoved(at)]);
                }
                self.queued.push_back(vec![egui::Event::PointerMoved(to), press(to, false)]);
            }
            Step::Key(key, modifiers) => {
                let press =
                    |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                self.queued.push_back(vec![press(true)]);
                self.queued.push_back(vec![press(false)]);
            }
            Step::Type(text) => self.queued.push_back(vec![egui::Event::Text(text)]),
            Step::Theme(mode) => self.pending.push(Command::Shell(ShellCmd::SetTheme(mode))),
            Step::LogLevel(level) => {
                self.pending.push(Command::Shell(ShellCmd::SetDiagnostics(DiagnosticsPatch {
                    log_level: Some(level),
                    report_automatically: None,
                })))
            }
            Step::Shot(path) => {
                self.shooting.store(true, Ordering::SeqCst);
                let shooting = self.shooting.clone();
                let repaint = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let [w, h] = image.size;
                    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                    for p in &image.pixels {
                        let [r, g, b, _] = p.to_srgba_unmultiplied();
                        ppm.extend_from_slice(&[r, g, b]);
                    }
                    match std::fs::write(&path, ppm) {
                        Ok(()) => log::info!("Saved {path}"),
                        Err(e) => log::error!("Could not save {path}: {e}"),
                    }
                    shooting.store(false, Ordering::SeqCst);
                    repaint.request_repaint();
                });
            }
            Step::Agent(command) => {
                let origin = openspindle_app::Origin::Agent { client: "drive".into() };
                let outcome = self.core.execute(command.clone(), origin);
                log::info!("Agent {}: {outcome:?}", command.id());
            }
            Step::Open(path) => {
                self.pending.push(Command::Project(openspindle_app::ProjectCmd::Open(Some(path))));
            }
            Step::Save(path) => {
                self.pending.push(Command::Project(openspindle_app::ProjectCmd::SaveAs(Some(path))));
            }
            Step::Report(message) => self.reports.offer(MainError {
                event_id: example_id(&message),
                error: ErrorSummary { name: "Error".into(), message, stack: String::new() },
            }),
            Step::Model(path) => {
                self.pending.push(Command::Model(openspindle_app::ModelCmd::Add(Some(path))));
            }
            Step::Tag(id) => {
                self.pending.push(Command::Model(openspindle_app::ModelCmd::Tag {
                    id,
                    category: openspindle_ports::composition::Category::Fixture,
                    on: true,
                }));
            }
            Step::Drop(paths) => {
                self.drops = paths
                    .into_iter()
                    .map(|path| Arc::new(DroppedPath(path)) as egui::DroppedFileHandle)
                    .collect();
            }
            // As the user quits: Quit, then Discard where the scratch project has changes, then
            // quitting while a job runs where one does.
            Step::Quit => self.pending.extend([
                Command::Shell(ShellCmd::RequestClose),
                Command::Shell(ShellCmd::Unsaved(openspindle_app::UnsavedChoice::Discard)),
                Command::Shell(ShellCmd::ConfirmQuit),
            ]),
        }
    }
}

impl eframe::App for Drive {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.core.pump();
        self.advance(ctx);
        // Scripted runs keep painting, so waits pass in frames.
        ctx.request_repaint();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let view = self.presenter.view(self.core.state());
        self.shell.show(ui, &view, &mut self.intents);
        let mut commands = std::mem::take(&mut self.pending);
        commands.extend(self.intents.take());
        for command in &commands {
            match command {
                Command::View(openspindle_app::ViewCmd::Hover { .. }) => {}
                other => log::info!("Command {}: {other:?}", other.id()),
            }
        }
        if !commands.is_empty() {
            self.core.dispatch_all(commands);
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // The script owns the pointer and the keyboard: the real ones (someone's hand on the
        // mouse while it runs) would move the pointer between a scripted press and its release.
        raw_input.events.retain(|e| {
            !matches!(
                e,
                egui::Event::PointerMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::PointerGone
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::MouseMoved(_)
                    | egui::Event::Key { .. }
                    | egui::Event::Text(_)
                    | egui::Event::Zoom(_)
                    | egui::Event::ModifiersChanged(_)
            )
        });
        // egui takes no clicks in a window without focus; the script's run whether or not the
        // window is in front.
        raw_input.focused = true;
        if let Some(events) = self.queued.pop_front() {
            raw_input.events.extend(events);
        }
        raw_input.dropped_files.append(&mut self.drops);
    }
}

/// The core winds its tasks down and the viewer lets go of the GPU when the window closes.
impl Drop for Drive {
    fn drop(&mut self) {
        self.core.shutdown(Duration::from_secs(2));
        self.shell.shutdown();
    }
}

/// The window's device and the render pass the viewer draws in: as the root's (24-bit depth, 4
/// samples, the options below).
fn gpu(cc: &eframe::CreationContext<'_>) -> Option<(egui_wgpu::RenderState, openspindle_ui::GpuTarget)> {
    let state = cc.wgpu_render_state.clone()?;
    let target = openspindle_ui::GpuTarget {
        color_format: state.target_format,
        depth_format: egui_wgpu::depth_format_from_bits(DEPTH_BITS, 0)?,
        samples: state.msaa_samples,
    };
    Some((state, target))
}

/// Holds why the GPU device was lost, once it is (as the root wires it).
fn lost(cc: &eframe::CreationContext<'_>) -> Arc<std::sync::OnceLock<String>> {
    let lost = Arc::new(std::sync::OnceLock::new());
    if let Some(state) = &cc.wgpu_render_state {
        let (slot, repaint) = (lost.clone(), cc.egui_ctx.clone());
        state.device.set_device_lost_callback(move |_reason, message| {
            let _ = slot.set(message);
            repaint.request_repaint();
        });
    }
    lost
}

const DEPTH_BITS: u8 = 24;
const SAMPLES: u16 = 4;

fn main() -> eframe::Result {
    let _ = log::set_logger(&StderrLog);
    let debug = std::env::var("W6_LOG").is_ok_and(|level| level == "debug");
    log::set_max_level(if debug { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(runtime) => runtime,
        Err(e) => {
            log::error!("No runtime: {e}");
            return Ok(());
        }
    };
    let assets = match openspindle::paths::assets() {
        Ok(assets) => assets,
        Err(problem) => {
            log::error!("No assets folder: {problem}");
            return Ok(());
        }
    };
    // The run's data folder, never the app's: removed when the run ends.
    let scratch = match tempfile::Builder::new().prefix("openspindle-drive-").tempdir() {
        Ok(scratch) => scratch,
        Err(e) => {
            log::error!("No scratch folder: {e}");
            return Ok(());
        }
    };
    let compose_options = compose_options(assets, scratch.path());
    let reports = compose_options.host.reports.clone();
    let steps = parse(&std::env::var("W6_STEPS").unwrap_or_default());
    let zoom = window_zoom();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0 * zoom, 900.0 * zoom])
        // The person at the computer keeps the app they are working in.
        .with_active(false)
        // eframe skips the ui of a window other windows cover, and its events with it: the
        // script's window stays in front while it runs.
        .with_window_level(egui::WindowLevel::AlwaysOnTop);
    if let Some(at) = window_position() {
        viewport = viewport.with_position(at);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        depth_buffer: DEPTH_BITS,
        multisampling: SAMPLES,
        viewport,
        event_loop_builder: Some(Box::new(|_builder| {
            // Starting does not bring the app to the front.
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                _builder.with_activate_ignoring_other_apps(false);
            }
        })),
        ..Default::default()
    };
    let handle = runtime.handle().clone();
    let result = eframe::run_native(
        "openspindle-drive",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_zoom_factor(zoom);
            let repaint = cc.egui_ctx.clone();
            let waker: Waker = Arc::new(move || repaint.request_repaint());
            let (composed, simulator) = compose::services(&handle, compose_options)?;
            // Home's pictures drawn on the window's device; no file dialogs (the script opens
            // and saves by path) and no notifications.
            let gpu = gpu(cc);
            let pictures = gpu.as_ref().map(|(state, target)| openspindle_viewer::Gpu {
                device: state.device.clone(),
                queue: state.queue.clone(),
                target: *target,
            });
            let services = composed.finish(
                Arc::new(NoDialogs),
                Arc::new(openspindle_pictures::Pictures::new(pictures, openspindle_ui::picture_looks())),
                Arc::new(NoNotifications),
            );
            let core = Core::new(services, handle, waker, Arc::new(SystemClock));
            Ok(Box::new(Drive {
                core,
                presenter: Presenter::default(),
                shell: UiShell::new(&cc.egui_ctx, gpu, lost(cc)),
                intents: Intents::default(),
                reports,
                _simulator: simulator,
                steps,
                queued: VecDeque::new(),
                shooting: Arc::new(AtomicBool::new(false)),
                pending: Vec::new(),
                spin: None,
                drops: Vec::new(),
            }))
        }),
    );
    drop(scratch);
    result
}

/// The run's composition: kept in `scratch` (`ComposeOptions::scratch`), with what the `W6_*`
/// variables name in place of its folders, Fusion's ports and the simulator.
fn compose_options(assets: PathBuf, scratch: &Path) -> ComposeOptions {
    let mut options = ComposeOptions::scratch(assets, scratch);
    options.library = std::env::var_os("W6_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("openspindle-drive-models"));
    if let Some(folder) = std::env::var_os("W6_AGENTS") {
        options.agents = compose::scratch_agents(Path::new(&folder));
    }
    if let Some(folder) = std::env::var_os("W6_FUSION_ADDINS") {
        options.fusion_add_in = compose::scratch_fusion_add_in(Path::new(&folder));
    }
    if let Some(folder) = std::env::var_os("W6_PICTURES") {
        options.pictures = PathBuf::from(folder);
    }
    if let Some(folder) = std::env::var_os("W6_PCB") {
        options.pcb = PathBuf::from(folder);
    }
    // Fusion's add-in at a stand-in's loopback ports, never the real add-in's.
    let fusion_ports = std::env::var("W6_FUSION_PORTS").ok().and_then(|ports| {
        let (bridge, discovery) = ports.split_once(',')?;
        Some((bridge.trim().parse::<u16>().ok()?, discovery.trim().parse::<u16>().ok()?))
    });
    options.fusion = match fusion_ports {
        Some((38764, _) | (_, 38765)) => {
            log::error!("W6_FUSION_PORTS: those are the real add-in's");
            Fusion::Off
        }
        Some((bridge, discovery)) => Fusion::AtPorts { bridge, discovery },
        // Never the real add-in's ports: the user's own OpenSpindle listens there.
        None => Fusion::Off,
    };
    // The built-in simulator, only on a port given here, never an off-limits one.
    let port = std::env::var("OPENSPINDLE_SIMULATOR_PORT").ok().and_then(|p| p.parse::<u16>().ok());
    options.simulator = match (std::env::var_os("W6_SIMULATOR"), port) {
        (Some(_), Some(2222 | 2223 | 2241)) => {
            log::error!("W6_SIMULATOR: that port is off limits");
            Simulator::Off
        }
        (Some(folder), Some(_)) => Simulator::In(PathBuf::from(folder)),
        _ => Simulator::Off,
    };
    options
}

/// An Error ID's shape (32 hex digits) for an example error, from its message.
fn example_id(message: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let half = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        salt.hash(&mut hasher);
        message.hash(&mut hasher);
        hasher.finish()
    };
    format!("{:016x}{:016x}", half(0), half(1))
}

/// `W6_POS=X,Y`: where the window's top-left corner goes, in desktop points.
fn window_position() -> Option<[f32; 2]> {
    let text = std::env::var("W6_POS").ok()?;
    let (x, y) = text.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

/// `W6_ZOOM=Z`: the window's and egui's zoom, 0.5–1 (1 when unset).
fn window_zoom() -> f32 {
    std::env::var("W6_ZOOM")
        .ok()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .map_or(1.0, |z| z.clamp(0.5, 1.0))
}
