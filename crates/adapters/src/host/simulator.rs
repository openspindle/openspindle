//! The built-in simulator: the server of the simulator a machine definition brings (`DefinitionSimulator`), run
//! by Node.js as a child process while its Settings switch is on (on the loopback address,
//! announced for discovery, without a camera stream). Host's `SimulatorService` keeps its settings
//! in simulator.json and says where it listens; this runs it as they say.
//!
//! The child reads its stdin: a speed per line, and its end stops it. The app holds the only end
//! of that pipe, so the child never outlives the app, not even one that crashed.

use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openspindle_domain::machines::catalog::MACHINE_DEFINITIONS;
use openspindle_domain::machines::definition::DefinitionSimulator;
use openspindle_host::simulator::{
    SIMULATOR_HOST, SIMULATOR_SPEEDS, SimulatorPatch as StoredPatch, SimulatorRun, SimulatorService,
};
use openspindle_ports::host::{SimulatorPatch, SimulatorSettings, SimulatorStatus};
use openspindle_ports::{BoxFuture, HostError, SimulatorControl};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};

/// How long it gets to listen once Node.js runs.
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a stopped one gets to close before it is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// The first Node.js that runs TypeScript as it is.
const NODE_MINIMUM: (u32, u32) = (22, 18);

/// What Node.js runs: the simulator's server, its first stdout line saying whether it listens.
const BOOT: &str = r#"
const [server, name, port, speed] = process.argv.slice(1)
let simulator = null
process.stdin.setEncoding("utf8")
process.stdin.on("end", () => {
  simulator?.close()
  process.exit(0)
})
let pending = ""
process.stdin.on("data", (chunk) => {
  pending += chunk
  const lines = pending.split("\n")
  pending = lines.pop()
  for (const line of lines) {
    const [word, value] = line.trim().split(" ")
    if (word === "speed" && simulator && Number(value) > 0) simulator.device.speed = Number(value)
  }
})
let serve
try {
  const { pathToFileURL } = await import("node:url")
  serve = await import(pathToFileURL(server).href)
} catch (error) {
  console.log(`failed It could not start: ${String(error?.message ?? error).split("\n")[0]}`)
  process.exit(1)
}
try {
  simulator = await serve.serveSimulator({
    name,
    port: Number(port),
    options: { ...serve.DEFAULT_SIMULATOR_OPTIONS, speed: Number(speed) },
    log: (message) => console.error(message),
  })
} catch (error) {
  const reason = error?.code === "EADDRINUSE" ? "another program listens there" : String(error?.message ?? error)
  console.log(`failed It could not listen on 127.0.0.1:${port}: ${reason}`)
  process.exit(1)
}
console.log("listening")
"#;

/// The running child: dropping it closes its stdin and stops it.
struct Run {
    port: u16,
    stdin: ChildStdin,
    _stop: oneshot::Sender<()>,
}

/// The built-in simulator, run as the settings say.
pub struct HostSimulator {
    service: Arc<SimulatorService>,
    file: PathBuf,
    /// The machine definition's simulator and its server.ts; None in an app whose machine definitions bring none.
    server: Option<(DefinitionSimulator, PathBuf)>,
    /// The service's, unless a change set another for this run.
    port: Mutex<u16>,
    status: Arc<Status>,
    /// Held while it starts, stops or changes speed, so changes apply in order.
    run: tokio::sync::Mutex<Option<Run>>,
    /// Rises each time it is stopped: an exit after that was asked for.
    generation: Arc<AtomicU64>,
    /// The app quits: nothing starts any more.
    closed: AtomicBool,
}

impl std::fmt::Debug for HostSimulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostSimulator").field("file", &self.file).field("server", &self.server).finish()
    }
}

/// The simulator kept in `user_data`, the one the machine definitions bring with its server in its folder beside
/// `assets` (the repository's): it starts if its setting is on. The app stops it with
/// [`HostSimulator::shutdown`].
pub fn launch(runtime: &Handle, user_data: &Path, assets: &Path) -> Arc<HostSimulator> {
    let root = assets.parent().unwrap_or(assets);
    let server = MACHINE_DEFINITIONS
        .iter()
        .find_map(|kit| kit.simulator)
        .map(|simulator| (simulator, root.join(simulator.server).join("server.ts")));
    let simulator = Arc::new(HostSimulator::new(user_data, server));
    let starting = simulator.clone();
    runtime.spawn(async move {
        if let Err(error) = starting.start().await {
            log::warn!("Simulator: {error}");
        }
    });
    simulator
}

impl HostSimulator {
    /// The simulator whose settings are in `user_data`, `server` the machine definition's simulator and its
    /// server.ts.
    pub fn new(user_data: &Path, server: Option<(DefinitionSimulator, PathBuf)>) -> Self {
        let service = Arc::new(SimulatorService::new(user_data));
        Self {
            port: Mutex::new(service.port()),
            status: Arc::new(Status {
                sender: watch::channel(SimulatorStatus::Stopped).0,
                service: service.clone(),
            }),
            service,
            file: user_data.join("simulator.json"),
            server,
            run: tokio::sync::Mutex::new(None),
            generation: Arc::new(AtomicU64::new(0)),
            closed: AtomicBool::new(false),
        }
    }

    /// At quit: stops it now, without waiting. A start under way is dropped when it finishes,
    /// or with the runtime.
    pub fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut run) = self.run.try_lock()
            && run.take().is_some()
        {
            log::info!("Simulator stopped");
        }
    }

    /// The machine definition's simulator and its server, where this build has the server.
    fn built(&self) -> Option<(DefinitionSimulator, &Path)> {
        self.server
            .as_ref()
            .filter(|(_, server)| server.is_file())
            .map(|(simulator, server)| (*simulator, server.as_path()))
    }

    fn port(&self) -> u16 {
        *self.port.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts or stops it to follow the settings, and gives it their speed.
    async fn apply(&self) {
        let mut run = self.run.lock().await;
        let settings = self.settings();
        if !settings.enabled || self.closed.load(Ordering::SeqCst) {
            self.generation.fetch_add(1, Ordering::SeqCst);
            if run.take().is_some() {
                log::info!("Simulator stopped");
            }
            self.status.set(SimulatorStatus::Stopped);
            return;
        }
        if let Some(current) = run.as_mut()
            && current.port == settings.port
        {
            let line = format!("speed {}\n", settings.speed);
            if current.stdin.write_all(line.as_bytes()).await.is_ok() && current.stdin.flush().await.is_ok() {
                return;
            }
        }
        // Not running, on another port, or its stdin is gone: a new one.
        self.generation.fetch_add(1, Ordering::SeqCst);
        run.take();
        let Some((simulator, server)) = self.built() else {
            log::info!("Simulator: none is in this build");
            self.status.set(SimulatorStatus::Stopped);
            return;
        };
        self.status.set(SimulatorStatus::Starting);
        match self.spawn(simulator, server, settings).await {
            Ok(started) if !self.closed.load(Ordering::SeqCst) => {
                log::info!("Simulator listening on {SIMULATOR_HOST}:{}", settings.port);
                *run = Some(started);
                self.status.set(SimulatorStatus::Running { port: settings.port });
            }
            Ok(_) => {
                self.status.set(SimulatorStatus::Stopped);
            }
            Err(message) => {
                log::warn!("Simulator could not start: {message}");
                self.status.set(SimulatorStatus::Failed { message });
            }
        }
    }

    /// Runs Node.js on the server, and waits until it listens. The error is in words for the user.
    async fn spawn(
        &self,
        simulator: DefinitionSimulator,
        server: &Path,
        settings: SimulatorSettings,
    ) -> Result<Run, String> {
        let node = find_node().ok_or_else(|| {
            format!("It needs Node.js {}.{} or later, which was not found.", NODE_MINIMUM.0, NODE_MINIMUM.1)
        })?;
        check_version(&node).await?;
        let mut command = Command::new(&node);
        command
            .arg("--input-type=module")
            .arg("--eval")
            .arg(BOOT)
            .arg(server)
            .arg(simulator.name)
            .arg(settings.port.to_string())
            .arg(settings.speed.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(folder) = server.parent() {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command.spawn().map_err(|error| format!("Node.js did not start: {error}."))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("Node.js did not start: its output is not readable.".into());
        };
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::debug!("Simulator: {line}");
            }
        });
        let mut stdout = BufReader::new(stdout).lines();
        let first = match tokio::time::timeout(READY_TIMEOUT, stdout.next_line()).await {
            Ok(Ok(line)) => line,
            Ok(Err(error)) => return Err(format!("Its output could not be read: {error}.")),
            Err(_) => return Err(format!("It did not listen within {} seconds.", READY_TIMEOUT.as_secs())),
        };
        match first.as_deref() {
            Some("listening") => {}
            Some(line) => return Err(format!("{}.", line.strip_prefix("failed ").unwrap_or(line))),
            None => {
                let exit = child.wait().await.ok();
                return Err(format!("It stopped as it started ({}).", describe(exit)));
            }
        }
        tokio::spawn(async move {
            while let Ok(Some(line)) = stdout.next_line().await {
                log::debug!("Simulator: {line}");
            }
        });
        let (stop, stopped) = oneshot::channel();
        supervise(child, stopped, self.generation.clone(), self.status.clone());
        Ok(Run { port: settings.port, stdin, _stop: stop })
    }
}

/// Waits for the child: a stop closes it (or kills it, if it lingers), and an exit nobody asked
/// for is a failure.
fn supervise(
    mut child: Child,
    stopped: oneshot::Receiver<()>,
    generation: Arc<AtomicU64>,
    status: Arc<Status>,
) {
    let started = generation.load(Ordering::SeqCst);
    tokio::spawn(async move {
        tokio::select! {
            exit = child.wait() => {
                if generation.load(Ordering::SeqCst) == started {
                    let message = format!("It stopped unexpectedly ({}).", describe(exit.ok()));
                    log::warn!("Simulator: {message}");
                    status.set(SimulatorStatus::Failed { message });
                }
            }
            _ = stopped => {
                // Its stdin closed with the run: it closes by itself.
                if tokio::time::timeout(STOP_TIMEOUT, child.wait()).await.is_err() {
                    log::warn!("Simulator did not stop: killed");
                    if let Err(error) = child.kill().await {
                        log::warn!("Simulator could not be killed: {error}");
                    }
                }
            }
        }
    });
}

/// Whether it runs: for the app (the watch) and host's service alike.
struct Status {
    sender: watch::Sender<SimulatorStatus>,
    service: Arc<SimulatorService>,
}

impl Status {
    fn set(&self, status: SimulatorStatus) {
        let run = match &status {
            SimulatorStatus::Running { .. } => SimulatorRun { running: true, error: None },
            SimulatorStatus::Failed { message } => {
                SimulatorRun { running: false, error: Some(message.clone()) }
            }
            SimulatorStatus::Stopped | SimulatorStatus::Starting => SimulatorRun::default(),
        };
        self.service.set_run(run);
        self.sender.send_replace(status);
    }
}

impl Drop for HostSimulator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl SimulatorControl for HostSimulator {
    fn settings(&self) -> SimulatorSettings {
        let stored = self.service.settings();
        SimulatorSettings { enabled: stored.enabled, port: self.port(), speed: stored.speed }
    }

    fn status(&self) -> watch::Receiver<SimulatorStatus> {
        self.status.sender.subscribe()
    }

    fn update(&self, patch: SimulatorPatch) -> BoxFuture<'_, Result<SimulatorSettings, HostError>> {
        Box::pin(async move {
            if let Some(speed) = patch.speed
                && !SIMULATOR_SPEEDS.contains(&speed)
            {
                return Err(HostError::Refused(format!("{speed}× is not one of its speeds.")));
            }
            if patch.enabled == Some(true) && self.built().is_none() {
                return Err(HostError::NotAvailable("This build does not include the simulator.".into()));
            }
            if patch.port == Some(0) {
                return Err(HostError::Refused("Port 0 is not a port it can listen on.".into()));
            }
            let service = self.service.clone();
            let stored = StoredPatch { enabled: patch.enabled, speed: patch.speed };
            let io = |message: String| HostError::Io { path: self.file.clone(), message };
            tokio::task::spawn_blocking(move || service.update(stored))
                .await
                .map_err(|error| io(error.to_string()))?
                .map_err(|error| io(error.to_string()))?;
            // The port is for this run only, as OPENSPINDLE_SIMULATOR_PORT's.
            if let Some(port) = patch.port {
                *self.port.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = port;
            }
            self.apply().await;
            Ok(self.settings())
        })
    }

    fn start(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            self.apply().await;
            Ok(())
        })
    }

    fn stop(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let mut run = self.run.lock().await;
            self.generation.fetch_add(1, Ordering::SeqCst);
            if run.take().is_some() {
                log::info!("Simulator stopped");
            }
            self.status.set(SimulatorStatus::Stopped);
            Ok(())
        })
    }

    fn set_speed(&self, speed: u8) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            self.update(SimulatorPatch { speed: Some(speed), ..SimulatorPatch::default() }).await.map(|_| ())
        })
    }
}

/// Node.js on the PATH, else where installers put it (an app opened from the Finder has a short
/// PATH): Homebrew, the official installer, Volta, then nvm's newest.
fn find_node() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "node.exe" } else { "node" };
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(exe));
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut known = vec![PathBuf::from("/opt/homebrew/bin/node"), PathBuf::from("/usr/local/bin/node")];
    if let Some(files) = std::env::var_os("ProgramFiles") {
        known.push(PathBuf::from(files).join("nodejs").join(exe));
    }
    if let Some(home) = &home {
        known.push(home.join(".volta/bin").join(exe));
    }
    if let Some(found) = on_path.chain(known).find(|candidate| candidate.is_file()) {
        return Some(found);
    }
    let versions = std::fs::read_dir(home?.join(".nvm/versions/node")).ok()?;
    versions
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let version = parse_version(&entry.file_name().to_string_lossy())?;
            Some((version, entry.path().join("bin").join(exe)))
        })
        .filter(|(_, node)| node.is_file())
        .max_by_key(|(version, _)| *version)
        .map(|(_, node)| node)
}

/// Whether `node` runs TypeScript as it is.
async fn check_version(node: &Path) -> Result<(), String> {
    let output = Command::new(node)
        .arg("--version")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| format!("Node.js did not run: {error}."))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    match parse_version(&text) {
        Some((major, minor, _)) if (major, minor) >= NODE_MINIMUM => Ok(()),
        _ => Err(format!(
            "It needs Node.js {}.{} or later; this computer has {}.",
            NODE_MINIMUM.0,
            NODE_MINIMUM.1,
            if text.is_empty() { "another" } else { &text }
        )),
    }
}

/// `v24.15.0` as its numbers.
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.trim().trim_start_matches('v').split('.').map(|part| part.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

fn describe(exit: Option<ExitStatus>) -> String {
    match exit.and_then(|status| status.code()) {
        Some(code) => format!("exit code {code}"),
        None => "no exit code".into(),
    }
}
