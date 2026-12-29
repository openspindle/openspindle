//! Settings › Privacy (`host::diagnostics`): how much the app's log records, and whether errors
//! are reported automatically. settings.json in the data folder keeps them; a change applies to
//! the log at once.

use std::sync::Arc;

use openspindle_host::diagnostics::{
    AppLog, DiagnosticsPatch as StoredPatch, DiagnosticsSettings as Stored, DiagnosticsSettingsStore,
    LogLevel as StoredLevel,
};
use openspindle_ports::host::{Diagnostics, DiagnosticsPatch, LogLevel};
use openspindle_ports::{BoxFuture, DiagnosticsSettings, HostError};

pub struct HostDiagnostics {
    store: Arc<DiagnosticsSettingsStore>,
    log: Arc<AppLog>,
    /// The build has somewhere to send error reports.
    reporting: bool,
}

impl HostDiagnostics {
    pub fn new(store: Arc<DiagnosticsSettingsStore>, log: Arc<AppLog>, reporting: bool) -> Self {
        Self { store, log, reporting }
    }
}

impl DiagnosticsSettings for HostDiagnostics {
    fn get(&self) -> Diagnostics {
        of_stored(self.store.get())
    }

    fn update(&self, patch: DiagnosticsPatch) -> BoxFuture<'_, Result<Diagnostics, HostError>> {
        let store = self.store.clone();
        let log = self.log.clone();
        let stored = StoredPatch {
            log_level: patch.log_level.map(to_stored),
            report_automatically: patch.report_automatically,
        };
        Box::pin(async move {
            let settings = tokio::task::spawn_blocking(move || store.update(stored))
                .await
                .map_err(|error| HostError::NotAvailable(error.to_string()))?
                .map_err(|error| HostError::Io {
                    path: "settings.json".into(),
                    message: error.to_string(),
                })?;
            log.set_level(settings.log_level);
            Ok(of_stored(settings))
        })
    }

    fn reporting(&self) -> bool {
        self.reporting
    }
}

fn of_stored(settings: Stored) -> Diagnostics {
    Diagnostics {
        log_level: match settings.log_level {
            StoredLevel::Error => LogLevel::Error,
            StoredLevel::Warn => LogLevel::Warning,
            StoredLevel::Info => LogLevel::Info,
            StoredLevel::Debug => LogLevel::Debug,
        },
        report_automatically: settings.report_automatically,
    }
}

/// The log has no level below Debug: Trace records as much as Debug.
fn to_stored(level: LogLevel) -> StoredLevel {
    match level {
        LogLevel::Error => StoredLevel::Error,
        LogLevel::Warning => StoredLevel::Warn,
        LogLevel::Info => StoredLevel::Info,
        LogLevel::Debug | LogLevel::Trace => StoredLevel::Debug,
    }
}
