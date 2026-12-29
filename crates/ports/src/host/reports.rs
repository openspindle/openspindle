//! Error reports: what went wrong this run, and what of it may leave the computer.

use serde::{Deserialize, Serialize};

use crate::Millis;

/// A report as the error toast and the report dialog list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    /// The Error ID the user can quote.
    pub id: String,
    pub title: String,
    pub at: Millis,
    /// It was sent (automatically, or by the user).
    pub sent: bool,
    /// It waits for the user's Send.
    pub held: bool,
}

/// A report's text, for Copy and Open GitHub issue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportDetails {
    pub summary: ReportSummary,
    pub message: String,
    /// What led to it, as the app recorded it; no project or program contents.
    pub context: String,
}
