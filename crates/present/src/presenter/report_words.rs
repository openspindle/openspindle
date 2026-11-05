//! Why an error report cannot be sent now, or how sending or opening it went, as views say it.

use openspindle_ports::ReportReason;

/// A report reason as a sentence.
pub(crate) fn report_text(reason: &ReportReason) -> String {
    match reason {
        ReportReason::TraceNotExported { error } => format!("The protocol trace was not exported: {error}"),
        ReportReason::LogNotExported { error } => format!("The log was not exported: {error}"),
        ReportReason::Sent => "The report was sent.".to_owned(),
        ReportReason::Sending => "Sending the report…".to_owned(),
        ReportReason::AnotherSending => "A report is being sent.".to_owned(),
        ReportReason::CannotSend => "This report cannot be sent.".to_owned(),
        ReportReason::NoLongerListed => "This error is no longer listed.".to_owned(),
        ReportReason::NotSent { error } => format!("The report was not sent: {error}"),
        ReportReason::IssueNotOpened { error } => format!("The GitHub issue did not open: {error}"),
        ReportReason::ReleasesNotOpened { error } => format!("The releases page did not open: {error}"),
    }
}
