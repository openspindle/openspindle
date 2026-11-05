//! Error reports (`host::reports::ErrorReports`): the errors the host offers this run, as the
//! reports port lists them; Send, as the user chooses; and the app's log (`AppLog`).
//!
//! Nothing here sends a report by itself: `send` is the user's Send in the error dialog, and
//! what leaves the computer otherwise is the host's gate's decision (Settings › Privacy).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use openspindle_host::diagnostics::AppLog;
use openspindle_host::reports::{ErrorReports, MainError};
use openspindle_ports::host::{ReportDetails, ReportSummary};
use openspindle_ports::{BoxFuture, HostError, ReportsPort};
use tokio::sync::watch;

/// Reports kept for the dialog, newest last.
const KEPT: usize = 20;

/// The reports listed so far, with what the dialog and the issue need of each.
#[derive(Debug, Default)]
struct Listed {
    details: Vec<ReportDetails>,
}

#[derive(Debug)]
struct Shared {
    reports: watch::Sender<Arc<[ReportSummary]>>,
    listed: Mutex<Listed>,
}

impl Shared {
    fn listed(&self) -> MutexGuard<'_, Listed> {
        self.listed.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Lists `details`, in place of an earlier report of the same id.
    fn list(&self, details: ReportDetails) {
        let mut listed = self.listed();
        listed.details.retain(|kept| kept.summary.id != details.summary.id);
        listed.details.push(details);
        let excess = listed.details.len().saturating_sub(KEPT);
        listed.details.drain(..excess);
        self.publish(&listed);
    }

    fn publish(&self, listed: &Listed) {
        let summaries: Vec<ReportSummary> = listed.details.iter().map(|d| d.summary.clone()).collect();
        self.reports.send_replace(Arc::from(summaries));
    }
}

/// The host's error reports and log.
pub struct HostReports {
    shared: Arc<Shared>,
    reports: Arc<ErrorReports>,
    log: Arc<AppLog>,
    listener: u64,
}

impl std::fmt::Debug for HostReports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostReports").field("shared", &self.shared).finish_non_exhaustive()
    }
}

impl Drop for HostReports {
    fn drop(&mut self) {
        self.reports.unsubscribe(self.listener);
    }
}

impl HostReports {
    /// The errors `reports` offers from now on (and those it kept while nothing listened), and
    /// `log` for Download log and Export Log….
    pub fn new(reports: Arc<ErrorReports>, log: Arc<AppLog>) -> Self {
        let shared =
            Arc::new(Shared { reports: watch::channel(Arc::from(Vec::new())).0, listed: Mutex::default() });
        let listing = Arc::clone(&shared);
        let held = reports.reporting();
        let listener = reports.subscribe(move |error| listing.list(details_of(error, held)));
        Self { shared, reports, log, listener }
    }
}

/// What the port says of an offered error: its Error ID, its message (or name) as the title.
fn details_of(error: &MainError, held: bool) -> ReportDetails {
    let summary = &error.error;
    let title = match summary.message.is_empty() {
        true => summary.name.clone(),
        false => summary.message.clone(),
    };
    let message = match summary.message.is_empty() {
        true => summary.name.clone(),
        false => format!("{}: {}", summary.name, summary.message),
    };
    ReportDetails {
        summary: ReportSummary { id: error.event_id.clone(), title, at: now_ms(), sent: false, held },
        message,
        context: summary.stack.clone(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

impl ReportsPort for HostReports {
    fn reports(&self) -> watch::Receiver<Arc<[ReportSummary]>> {
        self.shared.reports.subscribe()
    }

    fn details(&self, id: String) -> Option<ReportDetails> {
        self.shared.listed().details.iter().find(|details| details.summary.id == id).cloned()
    }

    fn send(&self, id: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            self.reports.send(&id).map_err(HostError::Refused)?;
            let mut listed = self.shared.listed();
            if let Some(details) = listed.details.iter_mut().find(|details| details.summary.id == id) {
                details.summary.sent = true;
                details.summary.held = false;
            }
            self.shared.publish(&listed);
            Ok(())
        })
    }

    fn log_bytes(&self, max_bytes: Option<usize>) -> BoxFuture<'_, Result<Arc<[u8]>, HostError>> {
        Box::pin(async move {
            let log = Arc::clone(&self.log);
            let read = tokio::task::spawn_blocking(move || log.read(max_bytes)).await;
            match read {
                Ok(Ok(text)) => Ok(Arc::from(text.into_bytes())),
                Ok(Err(error)) => Err(HostError::Io { path: "the log".into(), message: error.to_string() }),
                Err(error) => Err(HostError::NotAvailable(format!("The log could not be read: {error}"))),
            }
        })
    }
}
