//! AI agents on the host: the control channel's state as the app shows it, and installing
//! OpenSpindle in AI apps (`AgentsPort`). The control server reports to the hub; installing
//! writes Claude Desktop's config or runs Claude Code's `claude mcp add`, each exactly as the
//! Agents dialog shows it, once, when the user asks.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use openspindle_ports::BoxFuture;
use openspindle_ports::host::{AgentApp, AgentInstall, AgentsPort, AgentsStatus, HostError, InstallState};
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::endpoint;

/// The MCP server's name in the AI apps.
const SERVER_NAME: &str = "openspindle";
/// Claude Desktop's config file, in its config folder.
const CLAUDE_DESKTOP_CONFIG: &str = "claude_desktop_config.json";
/// The copy of Claude Desktop's config made before OpenSpindle first changes it.
const BACKUP_SUFFIX: &str = ".openspindle.bak";

const MCP_MISSING: &str = "openspindle-mcp is not beside the app.";
const DESKTOP_MISSING: &str = "Claude Desktop is not installed.";
const CODE_MISSING: &str = "Claude Code's claude command was not found.";
const CODE_DISABLED: &str = "Claude Code is not available.";

/// The control channel's state and the installs, shared by the root, its control server and
/// the app.
pub struct AgentsHub {
    status: watch::Sender<AgentsStatus>,
    clients: Mutex<Vec<String>>,
    setup: Setup,
}

/// What installing needs: where the MCP server and the token file are, and where Claude
/// Desktop keeps its config.
#[derive(Clone, Debug)]
pub struct Setup {
    /// `openspindle-mcp`, beside the app's executable.
    pub mcp: PathBuf,
    /// The control channel's token file, which the MCP server attaches with.
    pub control_file: PathBuf,
    /// Claude Desktop's config folder; None where this system has none.
    pub claude_desktop_dir: Option<PathBuf>,
    /// Claude Code is left alone: reported as not found, `claude` never looked up or run, Install
    /// refused (the drive example, whose scratch setup must not reach the user's own Claude Code).
    pub claude_code_disabled: bool,
}

impl Setup {
    /// The setup for an app whose executable is `exe` and whose data folder is `data_folder`, with
    /// Claude Desktop's config folder where this system keeps it.
    pub fn for_app(exe: &Path, data_folder: &Path) -> Self {
        let name = if cfg!(windows) { "openspindle-mcp.exe" } else { "openspindle-mcp" };
        Self {
            mcp: exe.with_file_name(name),
            control_file: endpoint::path_in(data_folder),
            claude_desktop_dir: claude_desktop_dir(),
            claude_code_disabled: false,
        }
    }
}

/// Claude Desktop's config folder: `~/Library/Application Support/Claude` on macOS,
/// `%APPDATA%\Claude` on Windows, `~/.config/Claude` elsewhere.
pub fn claude_desktop_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support/Claude"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("Claude"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".config")))
            .map(|config| config.join("Claude"))
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

impl AgentsHub {
    /// A hub that has not looked for the AI apps yet: only `refresh` and `install` look, off the
    /// caller's thread, so starting the app runs nothing of the user's.
    pub fn new(setup: Setup) -> Self {
        Self { status: watch::channel(AgentsStatus::default()).0, clients: Mutex::new(Vec::new()), setup }
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The channel listens on `port`, or no longer does.
    pub fn set_listening(&self, port: Option<u16>) {
        self.status.send_if_modified(|status| {
            let changed = status.listening != port || (port.is_some() && status.error.is_some());
            status.listening = port;
            if port.is_some() {
                status.error = None;
            }
            if port.is_none() {
                status.clients.clear();
            }
            changed
        });
        if port.is_none()
            && let Ok(mut clients) = self.clients.lock()
        {
            clients.clear();
        }
    }

    /// Why the channel could not start; None once it does.
    pub fn set_error(&self, error: Option<String>) {
        self.status.send_if_modified(|status| {
            let changed = status.error != error;
            status.error = error;
            changed
        });
    }

    /// `--control` keeps the channel on for this run.
    pub fn set_developer_override(&self, on: bool) {
        self.status.send_if_modified(|status| {
            let changed = status.developer_override != on;
            status.developer_override = on;
            changed
        });
    }

    /// A client said hello as `name`.
    pub(crate) fn client_joined(&self, name: &str) {
        self.with_clients(|clients| clients.push(name.to_owned()));
    }

    /// A client named `name` left.
    pub(crate) fn client_left(&self, name: &str) {
        self.with_clients(|clients| {
            if let Some(index) = clients.iter().position(|client| client == name) {
                clients.remove(index);
            }
        });
    }

    fn with_clients(&self, change: impl FnOnce(&mut Vec<String>)) {
        let Ok(mut clients) = self.clients.lock() else { return };
        change(&mut clients);
        let now = clients.clone();
        drop(clients);
        self.status.send_modify(|status| status.clients = now);
    }
}

impl AgentsPort for AgentsHub {
    fn status(&self) -> watch::Receiver<AgentsStatus> {
        self.status.subscribe()
    }

    fn refresh(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let setup = self.setup.clone();
            let found = tokio::task::spawn_blocking(move || installs(&setup))
                .await
                .map_err(|error| HostError::Format(format!("Looking for AI apps stopped: {error}")))?;
            self.status.send_if_modified(|status| {
                let changed = status.installs != found;
                status.installs = found;
                changed
            });
            Ok(())
        })
    }

    fn install(&self, app: AgentApp) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let setup = self.setup.clone();
            let result = tokio::task::spawn_blocking(move || match app {
                AgentApp::ClaudeDesktop => install_claude_desktop(&setup),
                AgentApp::ClaudeCode => install_claude_code(&setup),
            })
            .await
            .map_err(|error| HostError::Format(format!("Installing stopped: {error}")))?;
            let setup = self.setup.clone();
            if let Ok(found) = tokio::task::spawn_blocking(move || installs(&setup)).await {
                self.status.send_modify(|status| status.installs = found);
            }
            result
        })
    }
}

/// Each app's install as it is now.
fn installs(setup: &Setup) -> Vec<AgentInstall> {
    vec![claude_desktop_install(setup), claude_code_install(setup)]
}

// ---------------------------------------------------------------------------------------------
// Claude Desktop

/// The entry Install puts in Claude Desktop's `mcpServers`.
pub fn claude_desktop_entry(setup: &Setup) -> Value {
    json!({
        "command": setup.mcp.to_string_lossy(),
        "args": ["--client", "claude-desktop", "--attach", setup.control_file.to_string_lossy()],
    })
}

/// OpenSpindle in Claude Desktop, as its config in `setup.claude_desktop_dir` has it.
pub fn claude_desktop_install(setup: &Setup) -> AgentInstall {
    let target = setup
        .claude_desktop_dir
        .as_ref()
        .map(|dir| dir.join(CLAUDE_DESKTOP_CONFIG).to_string_lossy().into_owned())
        .unwrap_or_default();
    let install = |state, reason: Option<&str>| AgentInstall {
        app: AgentApp::ClaudeDesktop,
        state,
        target: target.clone(),
        reason: reason.map(str::to_owned),
    };
    if !setup.mcp.is_file() {
        return install(InstallState::NotFound, Some(MCP_MISSING));
    }
    let Some(dir) = setup.claude_desktop_dir.as_ref().filter(|dir| dir.is_dir()) else {
        return install(InstallState::NotFound, Some(DESKTOP_MISSING));
    };
    match read_config(&dir.join(CLAUDE_DESKTOP_CONFIG)) {
        Err(reason) => install(InstallState::NotFound, Some(&reason)),
        Ok(config) => match config.get("mcpServers").and_then(|servers| servers.get(SERVER_NAME)) {
            None => install(InstallState::Available, None),
            Some(entry) if *entry == claude_desktop_entry(setup) => install(InstallState::Installed, None),
            Some(_) => install(InstallState::Outdated, None),
        },
    }
}

/// Claude Desktop's config as JSON: an empty object when there is none yet.
fn read_config(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("Its config could not be read: {error}.")),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&text) {
        Ok(Value::Object(config)) => Ok(config),
        _ => Err("Its config is not valid JSON: fix or remove it first.".to_owned()),
    }
}

/// Puts OpenSpindle's entry in Claude Desktop's config, keeping everything else in it. The
/// config as it was is copied once, beside it, before OpenSpindle first changes it; the new one
/// is written whole and then moved into place.
pub fn install_claude_desktop(setup: &Setup) -> Result<(), HostError> {
    let current = claude_desktop_install(setup);
    if current.state == InstallState::NotFound {
        return Err(HostError::Refused(current.reason.unwrap_or_else(|| DESKTOP_MISSING.to_owned())));
    }
    let Some(dir) = setup.claude_desktop_dir.as_ref() else {
        return Err(HostError::Refused(DESKTOP_MISSING.to_owned()));
    };
    let path = dir.join(CLAUDE_DESKTOP_CONFIG);
    let io = |error: std::io::Error| HostError::Io { path: path.clone(), message: error.to_string() };
    let mut config = read_config(&path).map_err(HostError::Refused)?;
    let backup = dir.join(format!("{CLAUDE_DESKTOP_CONFIG}{BACKUP_SUFFIX}"));
    if path.is_file() && !backup.exists() {
        std::fs::copy(&path, &backup).map_err(io)?;
    }
    let servers = config.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(servers) = servers else {
        return Err(HostError::Refused("Its config's mcpServers is not an object: fix it first.".to_owned()));
    };
    servers.insert(SERVER_NAME.to_owned(), claude_desktop_entry(setup));
    let text = serde_json::to_string_pretty(&Value::Object(config))
        .map_err(|error| HostError::Format(error.to_string()))?;
    let temporary = dir.join(format!(".{CLAUDE_DESKTOP_CONFIG}.openspindle-new"));
    std::fs::write(&temporary, format!("{text}\n")).map_err(io)?;
    std::fs::rename(&temporary, &path).map_err(io)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Claude Code

/// The arguments of `claude` that install OpenSpindle, after the program.
fn claude_code_add_args(setup: &Setup) -> Vec<String> {
    vec![
        "mcp".into(),
        "add".into(),
        "--scope".into(),
        "user".into(),
        SERVER_NAME.into(),
        "--".into(),
        setup.mcp.to_string_lossy().into_owned(),
        "--client".into(),
        "claude-code".into(),
        "--attach".into(),
        setup.control_file.to_string_lossy().into_owned(),
    ]
}

/// The command line Install runs, as the dialog shows it and a user would type it.
pub fn claude_code_command_line(setup: &Setup) -> String {
    std::iter::once("claude".to_owned())
        .chain(claude_code_add_args(setup).iter().map(|arg| quoted(arg)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `arg` as a shell would read it back.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && arg.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@".contains(c)) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// Where Claude Code's `claude` is: on PATH, in the places its installers put it, or as the
/// user's login shell finds it (apps started from the Finder get a short PATH).
fn find_claude() -> Option<PathBuf> {
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join(name));
    let usual = home()
        .into_iter()
        .flat_map(|home| {
            [".claude/local", ".local/bin", ".npm-global/bin", ".bun/bin"]
                .map(|dir| home.join(dir).join(name))
        })
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(|dir| Path::new(dir).join(name)));
    if let Some(found) = on_path.chain(usual).find(|path| path.is_file()) {
        return Some(found);
    }
    if cfg!(windows) {
        return None;
    }
    // The only shell call: a fixed lookup, no input of ours in it.
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let output = Command::new(shell).args(["-lc", "command -v claude"]).output().ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    (output.status.success() && path.is_file()).then_some(path)
}

/// OpenSpindle in Claude Code, as `claude mcp get` reports it.
pub fn claude_code_install(setup: &Setup) -> AgentInstall {
    let install = |state, reason: Option<&str>| AgentInstall {
        app: AgentApp::ClaudeCode,
        state,
        target: claude_code_command_line(setup),
        reason: reason.map(str::to_owned),
    };
    if setup.claude_code_disabled {
        return install(InstallState::NotFound, Some(CODE_DISABLED));
    }
    if !setup.mcp.is_file() {
        return install(InstallState::NotFound, Some(MCP_MISSING));
    }
    let Some(claude) = find_claude() else {
        return install(InstallState::NotFound, Some(CODE_MISSING));
    };
    match Command::new(&claude).args(["mcp", "get", SERVER_NAME]).output() {
        Ok(output) if output.status.success() => {
            let shown = String::from_utf8_lossy(&output.stdout);
            let ours = shown.contains(setup.mcp.to_string_lossy().as_ref())
                && shown.contains(setup.control_file.to_string_lossy().as_ref());
            install(if ours { InstallState::Installed } else { InstallState::Outdated }, None)
        }
        Ok(_) => install(InstallState::Available, None),
        Err(error) => install(InstallState::NotFound, Some(&format!("claude could not run: {error}."))),
    }
}

/// Runs `claude mcp add` as the dialog shows it, after `claude mcp remove` when OpenSpindle is
/// installed already (an older one, or this one again). Each is its program and arguments, never a shell line.
pub fn install_claude_code(setup: &Setup) -> Result<(), HostError> {
    if setup.claude_code_disabled {
        return Err(HostError::Refused(CODE_DISABLED.to_owned()));
    }
    let current = claude_code_install(setup);
    if current.state == InstallState::NotFound {
        return Err(HostError::Refused(current.reason.unwrap_or_else(|| CODE_MISSING.to_owned())));
    }
    let Some(claude) = find_claude() else {
        return Err(HostError::Refused(CODE_MISSING.to_owned()));
    };
    let run = |args: &[String]| -> Result<(), HostError> {
        let output = Command::new(&claude)
            .args(args)
            .output()
            .map_err(|error| HostError::Refused(format!("claude could not run: {error}.")))?;
        if output.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(HostError::Refused(format!("claude {} failed: {}", args.join(" "), said.trim())))
    };
    if matches!(current.state, InstallState::Outdated | InstallState::Installed) {
        run(&["mcp".into(), "remove".into(), "--scope".into(), "user".into(), SERVER_NAME.into()])?;
    }
    run(&claude_code_add_args(setup))
}
