//! Why an error report cannot be sent now, or how sending or opening it went.

use serde::{Deserialize, Serialize};

/// Why an error report cannot be sent now, or how sending or opening it went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "report", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ReportReason {
    /// "The protocol trace was not exported: …"
    TraceNotExported {
        error: String,
    },
    /// "The log was not exported: …"
    LogNotExported {
        error: String,
    },
    /// "The report was sent."
    Sent,
    /// "Sending the report…"
    Sending,
    /// "A report is being sent."
    AnotherSending,
    /// "This report cannot be sent."
    CannotSend,
    /// "This error is no longer listed."
    NoLongerListed,
    NotSent {
        error: String,
    },
    IssueNotOpened {
        error: String,
    },
    ReleasesNotOpened {
        error: String,
    },
}
