//! Diagnostics settings: how much the log records, and whether errors are reported
//! automatically (Settings › Privacy).

use serde::{Deserialize, Serialize};

/// How much the log records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Error,
    Warning,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub log_level: LogLevel,
    pub report_automatically: bool,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self { log_level: LogLevel::Info, report_automatically: true }
    }
}

/// The settings a change sets; the others stay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_level: Option<LogLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_automatically: Option<bool>,
}
