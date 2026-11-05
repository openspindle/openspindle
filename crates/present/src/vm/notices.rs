//! The notices' view models (P06), with the error report and load issues dialogs.

use std::time::Duration;

use openspindle_app::NoticeId;

use super::{ActionVm, HeaderVm, ItemRowVm, Severity};

/// A notice on show.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeVm {
    pub id: NoticeId,
    /// Its level, drawn with [`Severity::notice_icon`].
    pub severity: Severity,
    pub message: String,
    /// A second line under the message.
    pub description: Option<String>,
    /// Its button ("Report…", "Reset Now", "Undo"), dismissing the notice after its command.
    pub action: Option<ActionVm>,
    /// Work under way: a spinner shows in place of the icon.
    pub loading: bool,
    /// It goes by itself this long after it shows; None stays until dismissed.
    pub expires_after: Option<Duration>,
    pub dismiss: ActionVm,
}

/// The error report dialog: the error, its ID to quote, the log, a
/// GitHub issue, and Send when the report waits for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorReportVm {
    /// "Error Report", the error's message under it.
    pub header: HeaderVm,
    /// "Error ID".
    pub error_id_label: &'static str,
    pub error_id: String,
    /// "Copy", and "Copied" for a moment after.
    pub copy: &'static str,
    pub copied: &'static str,
    /// "Export Log": the log through the save dialog.
    pub download_log: ActionVm,
    pub open_issue: ActionVm,
    /// "Send Report", "Sending…" or "Report Sent"; only for a report the user may send.
    pub send: Option<ActionVm>,
    pub close: ActionVm,
}

/// What the stored libraries could not read.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadIssuesVm {
    /// "Restore Failed", led by a warning's icon.
    pub header: HeaderVm,
    /// A row per stored document, in the order they were found, its problems under it with where
    /// each backup went.
    pub documents: Vec<ItemRowVm>,
    /// "Close".
    pub close: ActionVm,
}
