//! The app's log and its settings (the app's diagnostics): one text file in the system's
//! log folder, written for the host itself, the page and the machine, one record per line.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fs::{iso_utc, now_ms, write_atomic};
use crate::listeners::Listeners;

/// Past this size the log rolls over to the earlier file, so it keeps 4 to 8 MB.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const CURRENT: &str = "openspindle.log";
const EARLIER: &str = "openspindle.1.log";
/// At most this much of the log goes with a report.
pub const REPORT_LOG_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }

    fn of(level: log::Level) -> Self {
        match level {
            log::Level::Error => Self::Error,
            log::Level::Warn => Self::Warn,
            log::Level::Info => Self::Info,
            log::Level::Debug | log::Level::Trace => Self::Debug,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSource {
    Main,
    Renderer,
    Machine,
}

impl LogSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Renderer => "renderer",
            Self::Machine => "machine",
        }
    }
}

struct LogState {
    level: LogLevel,
    directory: Option<PathBuf>,
    file: Option<File>,
    size: u64,
    echo: bool,
    /// Records before the log opened.
    waiting: Vec<String>,
}

/// A record as the log wrote it, for those who follow the log (error reports' breadcrumbs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenRecord {
    pub level: LogLevel,
    pub source: LogSource,
    pub text: String,
    pub time: u64,
}

/// The one log of the app. Records below the chosen level are left out; until the log is
/// opened, records wait in memory. It never takes the app down with it: a failed write is lost.
pub struct AppLog {
    state: Mutex<LogState>,
    records: Listeners<WrittenRecord>,
}

impl Default for AppLog {
    fn default() -> Self {
        Self {
            state: Mutex::new(LogState {
                level: LogLevel::Info,
                directory: None,
                file: None,
                size: 0,
                echo: false,
                waiting: Vec::new(),
            }),
            records: Listeners::default(),
        }
    }
}

/// A record as the log writes it: time, level, source, then the text, its continuation lines
/// indented.
fn line(level: LogLevel, source: LogSource, text: &str, time: u64) -> String {
    format!(
        "{} {:<5} {:<8} {}\n",
        iso_utc(time),
        level.label(),
        source.label(),
        text.replace("\r\n", "\n").replace('\n', "\n    ")
    )
}

impl AppLog {
    fn state(&self) -> std::sync::MutexGuard<'_, LogState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn open(&self, directory: &Path, level: LogLevel, echo: bool) {
        let mut state = self.state();
        state.level = level;
        state.echo = echo;
        if fs::create_dir_all(directory).is_err() {
            eprintln!("The log could not be opened in {}", directory.display());
            return;
        }
        state.directory = Some(directory.to_owned());
        state.size = fs::metadata(directory.join(CURRENT)).map(|metadata| metadata.len()).unwrap_or(0);
        if state.size > MAX_BYTES {
            roll_over(&mut state);
        }
        let waiting = std::mem::take(&mut state.waiting);
        for record in waiting {
            append(&mut state, &record);
        }
    }

    pub fn set_level(&self, level: LogLevel) {
        self.state().level = level;
    }

    pub fn level(&self) -> LogLevel {
        self.state().level
    }

    pub fn write(&self, level: LogLevel, source: LogSource, text: &str, time: Option<u64>) {
        let time = time.unwrap_or_else(now_ms);
        {
            let mut state = self.state();
            if level > state.level {
                return;
            }
            let record = line(level, source, text, time);
            if state.echo {
                eprint!("{record}");
            }
            if state.directory.is_none() {
                state.waiting.push(record);
            } else {
                append(&mut state, &record);
            }
        }
        if !self.records.is_empty() {
            self.records.emit(&WrittenRecord { level, source, text: text.to_owned(), time });
        }
    }

    /// Each record the log writes, as it writes it; the listener must not write to the log.
    pub fn subscribe(&self, listener: impl Fn(&WrittenRecord) + Send + Sync + 'static) -> u64 {
        self.records.add(listener)
    }

    /// The earlier and the current file, or their last `max_bytes`, starting at a whole line.
    pub fn read(&self, max_bytes: Option<usize>) -> io::Result<String> {
        let directory = {
            let mut state = self.state();
            if let Some(file) = state.file.as_mut() {
                let _ = file.flush();
            }
            state.directory.clone()
        };
        let Some(directory) = directory else { return Ok(String::new()) };
        let mut all = Vec::new();
        for name in [EARLIER, CURRENT] {
            match fs::read(directory.join(name)) {
                Ok(bytes) => all.extend(bytes),
                Err(error) if crate::fs::missing(&error) => {}
                Err(error) => return Err(error),
            }
        }
        match max_bytes {
            Some(max) if all.len() > max => {
                let tail = String::from_utf8_lossy(&all[all.len() - max..]).into_owned();
                Ok(tail.split_once('\n').map(|(_, rest)| rest.to_owned()).unwrap_or_default())
            }
            _ => Ok(String::from_utf8_lossy(&all).into_owned()),
        }
    }
}

fn append(state: &mut LogState, record: &str) {
    let bytes = record.len() as u64;
    if state.size + bytes > MAX_BYTES {
        roll_over(state);
    }
    if state.file.is_none() {
        let Some(directory) = state.directory.as_ref() else { return };
        state.file = OpenOptions::new().create(true).append(true).open(directory.join(CURRENT)).ok();
    }
    if let Some(file) = state.file.as_mut()
        && file.write_all(record.as_bytes()).is_ok()
    {
        state.size += bytes;
    }
}

/// Past MAX_BYTES the current file becomes the earlier one; failing that, it grows on.
fn roll_over(state: &mut LogState) {
    state.size = 0;
    state.file = None;
    if let Some(directory) = state.directory.as_ref() {
        let _ = fs::rename(directory.join(CURRENT), directory.join(EARLIER));
    }
}

/// The host's own `log::` records go to the app's log, as the main process's did.
impl log::Log for AppLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        LogLevel::of(metadata.level()) <= self.level()
    }

    fn log(&self, record: &log::Record<'_>) {
        // Libraries' debug chatter (tao, wry, hyper) stays out; their warnings and errors don't.
        let ours = record.target().starts_with("openspindle");
        if !ours && record.level() > log::Level::Warn {
            return;
        }
        self.write(LogLevel::of(record.level()), LogSource::Main, &record.args().to_string(), None);
    }

    fn flush(&self) {
        if let Some(file) = self.state().file.as_mut() {
            let _ = file.flush();
        }
    }
}

/// How much the log records, and whether errors are reported automatically.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticsSettings {
    pub log_level: LogLevel,
    pub report_automatically: bool,
}

pub const DEFAULT_DIAGNOSTICS_SETTINGS: DiagnosticsSettings =
    DiagnosticsSettings { log_level: LogLevel::Info, report_automatically: true };

/// A patch: the settings it sets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_level: Option<LogLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_automatically: Option<bool>,
}

impl DiagnosticsPatch {
    fn over(self, patch: Self) -> Self {
        Self {
            log_level: patch.log_level.or(self.log_level),
            report_automatically: patch.report_automatically.or(self.report_automatically),
        }
    }

    /// A setting that is missing or unreadable follows the default; the others stay, whatever
    /// version wrote the file and whatever other fields it carries.
    fn read(value: &Value) -> Self {
        Self {
            log_level: value.get("logLevel").and_then(|level| serde_json::from_value(level.clone()).ok()),
            report_automatically: value.get("reportAutomatically").and_then(Value::as_bool),
        }
    }
}

/// settings.json in the app's data folder keeps the settings the user changed; the others
/// follow the defaults, also when a version changes them.
pub struct DiagnosticsSettingsStore {
    file: PathBuf,
    chosen: Mutex<DiagnosticsPatch>,
}

impl DiagnosticsSettingsStore {
    pub fn new(user_data: &Path) -> Self {
        let file = user_data.join("settings.json");
        let chosen = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|value| DiagnosticsPatch::read(&value))
            .unwrap_or_default();
        Self { file, chosen: Mutex::new(chosen) }
    }

    fn chosen(&self) -> std::sync::MutexGuard<'_, DiagnosticsPatch> {
        self.chosen.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self) -> DiagnosticsSettings {
        let chosen = *self.chosen();
        DiagnosticsSettings {
            log_level: chosen.log_level.unwrap_or(DEFAULT_DIAGNOSTICS_SETTINGS.log_level),
            report_automatically: chosen
                .report_automatically
                .unwrap_or(DEFAULT_DIAGNOSTICS_SETTINGS.report_automatically),
        }
    }

    pub fn update(&self, patch: DiagnosticsPatch) -> io::Result<DiagnosticsSettings> {
        let mut chosen = self.chosen();
        let next = chosen.over(patch);
        let mut stored = serde_json::to_value(next).map_err(io::Error::other)?;
        stored.as_object_mut().map(|object| object.insert("version".into(), 1.into()));
        let contents = format!("{}\n", serde_json::to_string_pretty(&stored).map_err(io::Error::other)?);
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(&self.file, contents.as_bytes())?;
        *chosen = next;
        drop(chosen);
        Ok(self.get())
    }
}
