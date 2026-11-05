//! Error reports: Send once, for a report that waits for the user, one at a time.

use openspindle_ports::Availability;
use openspindle_ports::ReportReason;

use crate::state::AppState;

/// Whether the report `id` can be sent now.
pub(super) fn send(state: &AppState, id: &str) -> Availability {
    let reports = &state.reports;
    let report = reports.reports.iter().find(|report| report.id == id);
    if report.is_some_and(|report| report.sent) {
        return Availability::unavailable(ReportReason::Sent);
    }
    match reports.sending.as_deref() {
        Some(sending) if sending == id => return Availability::pending(ReportReason::Sending),
        Some(_) => return Availability::unavailable(ReportReason::AnotherSending),
        None => {}
    }
    match report.is_some_and(|report| report.held) {
        true => Availability::allowed(),
        false => Availability::unavailable(ReportReason::CannotSend),
    }
}
