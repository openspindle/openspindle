//! Error reports to the developers, through Sentry, when the build has a DSN
//! Reports leave the computer only when the user
//! lets them go automatically (Settings › Privacy) or sends one from the error dialog: until then
//! an error is held back here, the last 20, and sessions and everything else are dropped.
//! Feedback always goes, as only the user sends it.
//!
//! Every report passes the same gate (`submit`): the host's own events, such as a panic, and the
//! envelopes of any other Sentry SDK the app runs. What passes waits in an outbox on disk and is
//! sent from there, so a report made offline goes once the computer is online again. Without a
//! DSN nothing is sent; errors are logged under a local id and offered all the same.
//!
//! An unexpected error of the host (a panic) is logged, reported and offered to whoever
//! listens (`subscribe`), the page's error dialog in the desktop app.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use sentry::protocol::{Breadcrumb, Envelope, Level};
use sentry::types::Dsn;
use serde::Serialize;
use serde_json::Value;

use crate::diagnostics::{AppLog, DiagnosticsSettingsStore, LogLevel, LogSource};
use crate::fs::{now_ms, write_atomic};
use crate::listeners::Listeners;

/// Errors held back for the user to send, newest last.
const HELD_ERRORS: usize = 20;
/// A breadcrumb holds a log record's first line.
const BREADCRUMB_LENGTH: usize = 500;
/// How long the outbox waits to try again after Sentry could not be reached.
const RETRY: Duration = Duration::from_secs(60);
/// Envelopes kept to send at most; the oldest go first.
const OUTBOX_LIMIT: usize = 100;

/// What a report says about the app.
#[derive(Debug, Clone)]
pub struct ReportsConfig {
    /// The build's Sentry DSN; without one nothing is sent.
    pub dsn: Option<String>,
    /// "openspindle@<version>".
    pub release: String,
    /// "production" for a release build, else "development".
    pub environment: String,
    /// Where reports wait to be sent: a folder of the app's data folder.
    pub outbox: PathBuf,
}

/// An error as the error dialog shows it (`ErrorSummarySchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrorSummary {
    pub name: String,
    pub message: String,
    pub stack: String,
}

/// An error of the host, offered to the user to report (`MainErrorSchema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainError {
    pub event_id: String,
    pub error: ErrorSummary,
}

/// What an envelope carries: its error's id, if it carries an error, and its items' types.
struct Contents {
    event_id: Option<String>,
    types: Vec<String>,
}

/// Reads an envelope's header and its items' headers (develop.sentry.dev/sdk/envelopes): a JSON
/// line, then per item a JSON header line and its payload, of the header's length or to the line's
/// end.
fn contents(envelope: &[u8]) -> Option<Contents> {
    let mut rest = envelope;
    let line = |rest: &mut &[u8]| -> Option<Vec<u8>> {
        if rest.is_empty() {
            return None;
        }
        let end = rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
        let line = rest[..end].to_vec();
        *rest = rest.get(end + 1..).unwrap_or_default();
        Some(line)
    };
    let header: Value = serde_json::from_slice(&line(&mut rest)?).ok()?;
    let mut types = Vec::new();
    while let Some(item) = line(&mut rest) {
        if item.is_empty() {
            continue;
        }
        let item: Value = serde_json::from_slice(&item).ok()?;
        types.push(item.get("type")?.as_str()?.to_owned());
        match item.get("length").and_then(Value::as_u64) {
            Some(length) => {
                let length = usize::try_from(length).ok()?;
                rest = rest.get(length..)?;
                if rest.first() == Some(&b'\n') {
                    rest = &rest[1..];
                }
            }
            None => {
                line(&mut rest)?;
            }
        }
    }
    let event_id = header.get("event_id").and_then(Value::as_str).map(|id| id.replace('-', ""));
    Some(Contents { event_id: event_id.filter(|_| types.iter().any(|kind| kind == "event")), types })
}

/// Where reports go: the DSN's envelope endpoint, and how Sentry knows the sender.
struct Target {
    url: String,
    auth: String,
}

#[derive(Default)]
struct Gate {
    held: VecDeque<(String, Vec<u8>)>,
    /// Errors sent before they arrived here, still on their way from another SDK.
    approved: VecDeque<String>,
}

pub struct ErrorReports {
    config: ReportsConfig,
    target: Option<Target>,
    settings: Arc<DiagnosticsSettingsStore>,
    log: Arc<AppLog>,
    gate: Mutex<Gate>,
    /// Wakes the sender when something waits in the outbox.
    pending: (Mutex<bool>, Condvar),
    files: AtomicU64,
    listeners: Listeners<MainError>,
    /// Errors that happened while nothing listened; the next listener gets them.
    missed: Mutex<Vec<MainError>>,
    client: Mutex<Option<sentry::ClientInitGuard>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The shape Sentry's event ids have (32 hex digits), for errors logged by builds that do not
/// report: unique to this error, as nothing is looked up by it.
fn local_event_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let seed = format!("{}-{}-{}", std::process::id(), now_ms(), COUNT.fetch_add(1, Ordering::Relaxed));
    crate::text::sha256_hex(seed.as_bytes())[..32].to_owned()
}

/// The host's events as the gate takes them.
struct GateTransport(Weak<ErrorReports>);

impl sentry::Transport for GateTransport {
    fn send_envelope(&self, envelope: Envelope) {
        let Some(reports) = self.0.upgrade() else { return };
        let mut bytes = Vec::new();
        if envelope.to_writer(&mut bytes).is_ok() {
            reports.submit(&bytes);
        }
    }
}

impl ErrorReports {
    pub fn new(
        config: ReportsConfig,
        settings: Arc<DiagnosticsSettingsStore>,
        log: Arc<AppLog>,
    ) -> Arc<Self> {
        let target = config.dsn.as_deref().and_then(|dsn| Dsn::from_str(dsn).ok()).map(|dsn| Target {
            url: dsn.envelope_api_url().to_string(),
            auth: format!(
                "Sentry sentry_version=7, sentry_key={}, sentry_client=openspindle/{}",
                dsn.public_key(),
                config.release
            ),
        });
        Arc::new(Self {
            config,
            target,
            settings,
            log,
            gate: Mutex::default(),
            pending: (Mutex::new(true), Condvar::new()),
            files: AtomicU64::new(0),
            listeners: Listeners::default(),
            missed: Mutex::default(),
            client: Mutex::new(None),
        })
    }

    /// Whether this build reports errors: it was built with a Sentry DSN.
    pub fn reporting(&self) -> bool {
        self.target.is_some()
    }

    /// Starts reporting: the host's Sentry client, with the gate as its transport; its panics as
    /// offered errors; the log's records as breadcrumbs, so reports carry the log's last lines;
    /// and the sender, on a thread of its own. Call once, early.
    pub fn install(self: &Arc<Self>) {
        let previous = std::panic::take_hook();
        let reports = Arc::downgrade(self);
        std::panic::set_hook(Box::new(move |info| {
            if let Some(reports) = reports.upgrade() {
                reports.panicked(info);
            }
            previous(info);
        }));
        let Some(target) = self.target.as_ref() else { return };
        let transport: Arc<dyn sentry::TransportFactory> =
            Arc::new(Arc::new(GateTransport(Arc::downgrade(self))));
        let mut options = sentry::ClientOptions::default();
        options.dsn = self.config.dsn.as_deref().and_then(|dsn| dsn.parse().ok());
        options.release = Some(self.config.release.clone().into());
        options.environment = Some(self.config.environment.clone().into());
        options.send_default_pii = false;
        // The app's own handlers report panics; the contexts say what the system is.
        options.default_integrations = false;
        options.integrations = vec![Arc::new(sentry::integrations::contexts::ContextIntegration::new())];
        options.transport = Some(transport);
        *lock(&self.client) = Some(sentry::init(options));
        // Not its debug lines: at Debug, the page's include its own breadcrumbs.
        self.log.subscribe(|record| {
            if record.level == LogLevel::Debug {
                return;
            }
            let level = match record.level {
                LogLevel::Error => Level::Error,
                LogLevel::Warn => Level::Warning,
                _ => Level::Info,
            };
            let first_line = record.text.lines().next().unwrap_or("");
            sentry::add_breadcrumb(Breadcrumb {
                category: Some("log".into()),
                level,
                message: Some(first_line.chars().take(BREADCRUMB_LENGTH).collect()),
                data: [("process".to_owned(), Value::from(record.source.label()))].into_iter().collect(),
                ..Default::default()
            });
        });
        let reports = Arc::clone(self);
        let url = target.url.clone();
        let auth = target.auth.clone();
        let _ = std::thread::Builder::new()
            .name("Error reports".into())
            .spawn(move || reports.send_outbox(&url, &auth));
    }

    /// The gate: an envelope goes when reports are automatic or it carries feedback, or when
    /// the user already sent its error; an error is otherwise held back for the user to send,
    /// and the rest is dropped.
    pub fn submit(&self, envelope: &[u8]) {
        if !self.reporting() {
            return;
        }
        let Some(Contents { event_id, types }) = contents(envelope) else { return };
        if self.settings.get().report_automatically || types.iter().any(|kind| kind == "feedback") {
            return self.queue(envelope);
        }
        let Some(event_id) = event_id else { return };
        let mut gate = lock(&self.gate);
        if let Some(index) = gate.approved.iter().position(|id| *id == event_id) {
            gate.approved.remove(index);
            drop(gate);
            return self.queue(envelope);
        }
        gate.held.push_back((event_id, envelope.to_vec()));
        while gate.held.len() > HELD_ERRORS {
            gate.held.pop_front();
        }
    }

    /// Sends an error the user reports. It went already when reports are automatic; one still
    /// on its way from another SDK goes as it arrives.
    pub fn send(&self, event_id: &str) -> Result<(), String> {
        if !self.reporting() {
            return Err("This copy of OpenSpindle does not send error reports.".into());
        }
        let mut gate = lock(&self.gate);
        let Some(index) = gate.held.iter().position(|(id, _)| id == event_id) else {
            gate.approved.push_back(event_id.to_owned());
            while gate.approved.len() > HELD_ERRORS {
                gate.approved.pop_front();
            }
            return Ok(());
        };
        let (_, envelope) = gate.held.remove(index).unwrap_or_default();
        drop(gate);
        self.log.write(
            LogLevel::Info,
            LogSource::Main,
            &format!("Sending error {event_id}, as the user asked"),
            None,
        );
        self.queue(&envelope);
        Ok(())
    }

    /// Errors of the host; those that happened before anything listened come first.
    pub fn subscribe(&self, listener: impl Fn(&MainError) + Send + Sync + 'static) -> u64 {
        for error in std::mem::take(&mut *lock(&self.missed)) {
            listener(&error);
        }
        self.listeners.add(listener)
    }

    pub fn unsubscribe(&self, id: u64) {
        self.listeners.remove(id);
    }

    /// An unexpected error of the host: logged, reported, and offered to whoever listens.
    pub fn offer(&self, error: MainError) {
        if self.listeners.is_empty() {
            let mut missed = lock(&self.missed);
            missed.push(error);
            let excess = missed.len().saturating_sub(5);
            missed.drain(..excess);
        } else {
            self.listeners.emit(&error);
        }
    }

    fn panicked(&self, info: &std::panic::PanicHookInfo<'_>) {
        let message = sentry::integrations::panic::message_from_panic_info(info).to_owned();
        let location =
            info.location().map(|at| format!(" at {}:{}", at.file(), at.line())).unwrap_or_default();
        let event_id = if self.reporting() {
            let event = sentry::integrations::panic::PanicIntegration::new().event_from_panic_info(info);
            sentry::capture_event(event).simple().to_string()
        } else {
            local_event_id()
        };
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        self.log.write(
            LogLevel::Error,
            LogSource::Main,
            &format!("Error {event_id} in the main process: panicked{location}: {message}\n{stack}"),
            None,
        );
        self.offer(MainError {
            event_id,
            error: ErrorSummary {
                name: "Panic".into(),
                message: format!("{message}{location}").chars().take(4000).collect(),
                stack: stack.chars().take(20_000).collect(),
            },
        });
    }

    /// Puts an envelope in the outbox, and wakes the sender.
    fn queue(&self, envelope: &[u8]) {
        let name = format!("{:013}-{:06}.envelope", now_ms(), self.files.fetch_add(1, Ordering::Relaxed));
        let stored = std::fs::create_dir_all(&self.config.outbox)
            .and_then(|()| write_atomic(&self.config.outbox.join(name), envelope));
        if let Err(error) = stored {
            self.log.write(
                LogLevel::Warn,
                LogSource::Main,
                &format!("An error report could not be kept: {error}"),
                None,
            );
            return;
        }
        let (pending, wake) = &self.pending;
        *lock(pending) = true;
        wake.notify_one();
    }

    /// Sends what waits in the outbox, oldest first, and waits for more. What Sentry cannot
    /// take now (offline, or busy) is tried again a minute later; what it refuses is dropped.
    fn send_outbox(&self, url: &str, auth: &str) {
        let agent: ureq::Agent =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
        loop {
            let (pending, wake) = &self.pending;
            {
                let mut waiting = lock(pending);
                while !*waiting {
                    let (next, _) =
                        wake.wait_timeout(waiting, RETRY).unwrap_or_else(|poisoned| poisoned.into_inner());
                    waiting = next;
                    if !*waiting {
                        // A retry: look at the outbox again.
                        *waiting = true;
                    }
                }
                *waiting = false;
            }
            let mut names: Vec<PathBuf> = std::fs::read_dir(&self.config.outbox)
                .map(|entries| {
                    entries
                        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                        .filter(|path| path.extension().is_some_and(|extension| extension == "envelope"))
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            let excess = names.len().saturating_sub(OUTBOX_LIMIT);
            for old in names.drain(..excess) {
                let _ = std::fs::remove_file(old);
            }
            for path in names {
                let Ok(envelope) = std::fs::read(&path) else { continue };
                let sent = agent
                    .post(url)
                    .header("Content-Type", "application/x-sentry-envelope")
                    .header("X-Sentry-Auth", auth)
                    .send(&envelope[..]);
                match sent {
                    Ok(_) => {
                        let _ = std::fs::remove_file(&path);
                    }
                    Err(ureq::Error::StatusCode(status)) if status != 429 && status < 500 => {
                        self.log.write(
                            LogLevel::Warn,
                            LogSource::Main,
                            &format!("Sentry refused an error report ({status}); it was dropped"),
                            None,
                        );
                        let _ = std::fs::remove_file(&path);
                    }
                    // Offline, or Sentry is busy: the rest waits for the next try.
                    Err(_) => break,
                }
            }
        }
    }
}
