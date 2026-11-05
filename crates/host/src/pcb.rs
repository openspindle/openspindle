//! pcb2gcode, found and run: the program the user chose in PCB settings, or one where Homebrew installs it,
//! once it runs and reports its version; and running it without a shell, bounded in time and
//! output, killed on cancel. What OpenSpindle makes of its output is `domain::pcb::convert`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::fs::{missing, now_ms, write_atomic};

/// Where the user chooses pcb2gcode.
const SETTINGS: &str = "PCB settings";

/// Where pcb2gcode is looked for while the settings name none, in this order: Homebrew's on
/// Apple silicon, then Homebrew's on Intel Macs, where builds from source install it too.
/// Nothing else is searched: not the PATH, of which apps opened from the Dock get only the
/// system's part, and not Homebrew's versioned folders.
const INSTALLED: [&str; 2] = ["/opt/homebrew/bin/pcb2gcode", "/usr/local/bin/pcb2gcode"];

/// The pcb2gcode to run, and whether it was found rather than chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PcbRuntime {
    pub executable: String,
    pub version: String,
    pub found: bool,
}

/// pcb2gcode cannot run: none is chosen or found, or the one there does not run
/// (`SetupNeeded`), or it could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeError {
    #[error("{0}")]
    SetupNeeded(String),
    #[error("{0}")]
    Failed(String),
}

/// Why running a program failed: it did not start (`Start`, a runtime problem), or it ran
/// and failed, was cancelled, or went past its limits (`Run`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum ProcessError {
    #[error("{0}")]
    Start(String),
    #[error("{0}")]
    Run(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProcessLog {
    pub stdout: String,
    pub stderr: String,
}

fn base_name(executable: &str) -> String {
    Path::new(executable)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| executable.into())
}

#[cfg(unix)]
fn termination(status: &std::process::ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let signal = status.signal()?;
    let name = match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        10 => "SIGBUS",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => return Some(format!("signal {signal}")),
    };
    Some(name.into())
}

#[cfg(not(unix))]
fn termination(_status: &std::process::ExitStatus) -> Option<String> {
    None
}

/// The last `count` characters of `text`.
fn tail(text: &str, count: usize) -> &str {
    let skip = text.chars().count().saturating_sub(count);
    text.char_indices().nth(skip).map_or("", |(index, _)| &text[index..])
}

/// Runs a program without a shell, bounded in time and output, killed on cancel.
pub async fn run_process(
    executable: &str,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    log_limit: usize,
    cancel: &CancellationToken,
) -> Result<ProcessLog, ProcessError> {
    let name = base_name(executable);
    if cancel.is_cancelled() {
        return Err(ProcessError::Run("Cancelled.".into()));
    }
    let mut command = Command::new(executable);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child =
        command.spawn().map_err(|error| ProcessError::Start(format!("Could not start {name}: {error}")))?;
    let (mut stdout, mut stderr) = (child.stdout.take(), child.stderr.take());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let (mut out_open, mut err_open) = (true, true);
    let mut chunk_out = [0u8; 16 * 1024];
    let mut chunk_err = [0u8; 16 * 1024];
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let failure = loop {
        if !out_open && !err_open {
            break None;
        }
        tokio::select! {
            read = async { stdout.as_mut().unwrap().read(&mut chunk_out).await }, if out_open => match read {
                Ok(0) | Err(_) => out_open = false,
                Ok(length) => out.extend_from_slice(&chunk_out[..length]),
            },
            read = async { stderr.as_mut().unwrap().read(&mut chunk_err).await }, if err_open => match read {
                Ok(0) | Err(_) => err_open = false,
                Ok(length) => err.extend_from_slice(&chunk_err[..length]),
            },
            () = &mut deadline => break Some(format!("{name} exceeded its time limit.")),
            () = cancel.cancelled() => break Some("Cancelled.".to_owned()),
        }
        if out.len() + err.len() > log_limit {
            break Some(format!("{name} diagnostic output exceeded its limit."));
        }
    };
    if let Some(failure) = failure {
        let _ = child.kill().await;
        return Err(ProcessError::Run(failure));
    }
    let status = tokio::select! {
        status = child.wait() => status.map_err(|error| ProcessError::Run(error.to_string()))?,
        () = &mut deadline => {
            let _ = child.kill().await;
            return Err(ProcessError::Run(format!("{name} exceeded its time limit.")));
        }
        () = cancel.cancelled() => {
            let _ = child.kill().await;
            return Err(ProcessError::Run("Cancelled.".into()));
        }
    };
    let log = ProcessLog {
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    };
    let printed = if log.stderr.is_empty() { &log.stdout } else { &log.stderr };
    let output = tail(printed.trim(), 4000);
    // What a crashed program printed last is often an unrelated warning, not the reason.
    if let Some(signal) = termination(&status) {
        let last = if output.is_empty() { String::new() } else { format!(" Its last output: {output}") };
        return Err(ProcessError::Run(format!("{name} crashed ({signal}).{last}")));
    }
    if !status.success() {
        let code = status.code().map_or_else(|| "?".into(), |code| code.to_string());
        let output = if output.is_empty() { "No diagnostic output." } else { output };
        return Err(ProcessError::Run(format!("{name} failed (exit {code}): {output}")));
    }
    Ok(log)
}

/// The first line `pcb2gcode --version` prints, or None when it prints nothing.
async fn reported_version(
    executable: &str,
    cancel: &CancellationToken,
) -> Result<Option<String>, ProcessError> {
    let log =
        run_process(executable, &["--version".into()], None, Duration::from_secs(10), 16 * 1024, cancel)
            .await?;
    Ok(log.stdout.trim().lines().next().filter(|line| !line.is_empty()).map(str::to_owned))
}

async fn chosen_runtime(executable: &str, cancel: &CancellationToken) -> Result<PcbRuntime, RuntimeError> {
    match reported_version(executable, cancel).await {
        Ok(Some(version)) => Ok(PcbRuntime { executable: executable.into(), version, found: false }),
        Ok(None) => Err(RuntimeError::SetupNeeded(format!(
            "The program chosen as pcb2gcode in {SETTINGS} does not report its version."
        ))),
        Err(error) => Err(RuntimeError::SetupNeeded(format!(
            "The pcb2gcode chosen in {SETTINGS} does not run: {error}"
        ))),
    }
}

/// Why a program found without the user naming it is not used, or None when it is. It must be
/// theirs or the system's (owned by them or root), unchangeable by anyone else, and runnable,
/// so another account's install is never picked up.
#[cfg(unix)]
pub(crate) fn unusable(metadata: &std::fs::Metadata, owner: Option<u32>) -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    if metadata.uid() != 0 && Some(metadata.uid()) != owner {
        return Some("it belongs to another user");
    }
    if metadata.mode() & 0o022 != 0 {
        return Some("other users can change it");
    }
    if metadata.mode() & 0o111 == 0 {
        return Some("it cannot be run");
    }
    None
}

async fn found_runtime(owner: Option<u32>, cancel: &CancellationToken) -> Result<PcbRuntime, RuntimeError> {
    // Windows has no Homebrew, and automatic detection nowhere to look: the user chooses it.
    let mut problem = if cfg!(windows) {
        format!("Install pcb2gcode and choose pcb2gcode.exe in {SETTINGS}.")
    } else {
        format!(
            "Install pcb2gcode, with Homebrew for example (brew install pcb2gcode), or choose it in {SETTINGS}."
        )
    };
    #[cfg(unix)]
    for executable in INSTALLED {
        // Follows a link, such as Homebrew's, to the program itself.
        let Ok(metadata) = std::fs::metadata(executable) else { continue };
        if !metadata.is_file() {
            continue;
        }
        if let Some(reason) = unusable(&metadata, owner) {
            problem = format!(
                "Choose pcb2gcode in {SETTINGS}. The one at {executable} is not used because {reason}."
            );
            continue;
        }
        match reported_version(executable, cancel).await {
            Ok(Some(version)) => {
                return Ok(PcbRuntime { executable: executable.into(), version, found: true });
            }
            Ok(None) => {
                problem = format!(
                    "Reinstall pcb2gcode, or choose it in {SETTINGS}. The program at {executable} does not report its version."
                )
            }
            Err(error) => {
                problem = format!(
                    "Reinstall pcb2gcode, or choose it in {SETTINGS}. The one at {executable} does not run: {error}"
                )
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (owner, cancel, INSTALLED);
    Err(RuntimeError::SetupNeeded(problem))
}

/// The program's status as the settings show it (`PcbStatusSchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PcbStatus {
    pub executable: Option<String>,
    pub status: &'static str,
    pub message: String,
}

#[derive(Deserialize)]
struct Settings {
    executable: Option<String>,
}

/// PCB settings: the chosen pcb2gcode, kept in pcb.json, and the runtime it last verified.
pub struct PcbService {
    file: PathBuf,
    executable: Mutex<Option<String>>,
    verified: Mutex<Option<PcbRuntime>>,
    /// Who the app runs as: the owner of its data folder, which it made.
    owner: Option<u32>,
    /// Cancels what runs when the chosen program changes.
    jobs: Mutex<CancellationToken>,
    /// One conversion at a time; one waiting leaves the queue when it is cancelled.
    pub(crate) converting: tokio::sync::Mutex<()>,
    /// Problems loading the settings, for the log.
    pub load_problems: Vec<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl PcbService {
    pub fn new(user_data: &Path) -> Self {
        let file = user_data.join("pcb.json");
        let mut load_problems = Vec::new();
        let executable = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(settings) => settings.executable.filter(|executable| executable.len() <= 4096),
                Err(error) => {
                    let recovery = user_data.join(format!("pcb-invalid-{}.json", now_ms()));
                    let _ = std::fs::rename(&file, &recovery);
                    load_problems.push(format!(
                        "PCB settings could not be loaded. Using automatic detection; the original settings are kept at {}: {error}",
                        recovery.display()
                    ));
                    None
                }
            },
            Err(error) if missing(&error) => None,
            Err(error) => {
                load_problems.push(format!("PCB settings could not be loaded: {error}"));
                None
            }
        };
        #[cfg(unix)]
        let owner = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(user_data).ok().map(|metadata| metadata.uid())
        };
        #[cfg(not(unix))]
        let owner = None;
        Self {
            file,
            executable: Mutex::new(executable),
            verified: Mutex::new(None),
            owner,
            jobs: Mutex::new(CancellationToken::new()),
            converting: tokio::sync::Mutex::new(()),
            load_problems,
        }
    }

    pub fn executable(&self) -> Option<String> {
        lock(&self.executable).clone()
    }

    /// What a conversion that should stop when the chosen program changes watches.
    pub fn jobs(&self) -> CancellationToken {
        lock(&self.jobs).clone()
    }

    /// The pcb2gcode to run, verified once and then kept until it fails or the choice changes.
    pub async fn runtime(&self) -> Result<PcbRuntime, RuntimeError> {
        if let Some(runtime) = lock(&self.verified).clone() {
            return Ok(runtime);
        }
        let cancel = self.jobs();
        let runtime = match self.executable() {
            Some(executable) => chosen_runtime(&executable, &cancel).await,
            None => found_runtime(self.owner, &cancel).await,
        }?;
        *lock(&self.verified) = Some(runtime.clone());
        Ok(runtime)
    }

    /// A conversion found pcb2gcode does not run after all: the next one looks again.
    pub fn forget_runtime(&self) {
        *lock(&self.verified) = None;
    }

    /// Checking again also finds an install made while the app was open.
    pub async fn status(&self) -> PcbStatus {
        self.forget_runtime();
        self.health().await
    }

    async fn health(&self) -> PcbStatus {
        let executable = self.executable();
        match self.runtime().await {
            Ok(PcbRuntime { version, .. }) => {
                PcbStatus { executable, status: "ready", message: version.chars().take(2000).collect() }
            }
            Err(error) => PcbStatus {
                executable,
                status: if matches!(error, RuntimeError::SetupNeeded(_)) {
                    "needs-setup"
                } else {
                    "degraded"
                },
                message: error.to_string().chars().take(2000).collect(),
            },
        }
    }

    /// Chooses the program (None: find it automatically); what runs with the previous one stops.
    pub async fn set_executable(&self, executable: Option<String>) -> Result<PcbStatus, String> {
        let chosen = executable
            .map(|executable| executable.trim().to_owned())
            .filter(|executable| !executable.is_empty());
        if let Some(path) = chosen.as_deref() {
            check_executable(path)?;
        }
        let contents = serde_json::to_string_pretty(&serde_json::json!({ "executable": chosen }))
            .map_err(|error| error.to_string())?;
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        write_atomic(&self.file, contents.as_bytes()).map_err(|error| error.to_string())?;
        std::mem::replace(&mut *lock(&self.jobs), CancellationToken::new()).cancel();
        *lock(&self.executable) = chosen;
        self.forget_runtime();
        Ok(self.health().await)
    }
}

/// Only a program at an absolute path that the user can run.
fn check_executable(executable: &str) -> Result<(), String> {
    if !Path::new(executable).is_absolute() {
        return Err("Enter the full path of pcb2gcode.".into());
    }
    let metadata = std::fs::metadata(executable).ok().filter(std::fs::Metadata::is_file);
    let Some(metadata) = metadata else { return Err(format!("There is no program at {executable}.")) };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(format!("{executable} is not a program you can run."));
        }
    }
    #[cfg(not(unix))]
    let _ = metadata;
    Ok(())
}
