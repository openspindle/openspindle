//! Why a request is refused or not available, as views say it: a sentence as it came, a
//! parameter's issue by its row's label, and a run's step or what it is about before its reason.

use openspindle_ports::{LockReason, NotificationReason, ParamIssue, ParamIssueKind, Reason};

use super::agent_words::agent_text;
use super::flow_words::flow_text;
use super::fusion_words::fusion_text;
use super::import_words::import_text;
use super::library_words::library_text;
use super::machine_words::machine_text;
use super::param_words::param_label;
use super::pcb_words::pcb_text;
use super::progress_words::progress_text;
use super::project_words::project_text;
use super::report_words::report_text;
use crate::format::millimetres_trimmed;

/// A reason as a sentence.
pub fn reason_text(reason: &Reason) -> String {
    match reason {
        Reason::Text(text) => text.clone(),
        Reason::Param(issue) => issue_text(issue),
        Reason::Step { step, reason } => format!("Step {step}: {}", reason_text(reason)),
        Reason::About { name, reason } => format!("{name}: {}", reason_text(reason)),
        Reason::Progress(reason) => progress_text(reason),
        Reason::Import(reason) => import_text(reason),
        Reason::Report(reason) => report_text(reason),
        Reason::Library(reason) => library_text(reason),
        Reason::Fusion(reason) => fusion_text(reason),
        Reason::Pcb(reason) => pcb_text(reason),
        Reason::Agent(reason) => agent_text(reason),
        Reason::Project(reason) => project_text(reason),
        Reason::Flow(reason) => flow_text(reason),
        Reason::Machine(reason) => machine_text(reason),
        Reason::Notification(reason) => notification_text(reason),
    }
}

/// What is wrong with a parameter's value, naming it by its row's label.
pub(crate) fn issue_text(issue: &ParamIssue) -> String {
    let label = param_label(&issue.key);
    match &issue.kind {
        ParamIssueKind::Required => format!("{label} is required."),
        ParamIssueKind::NotWhole => format!("{label} must be a whole number."),
        ParamIssueKind::OutOfRange { min, max, unit } => {
            let unit = unit.as_deref().map_or(String::new(), |unit| format!(" {unit}"));
            let [min, max] = [min, max].map(|limit| limit.map(millimetres_trimmed));
            match (min, max) {
                (Some(min), Some(max)) => format!("{label} must be from {min} to {max}{unit}."),
                (Some(min), None) => format!("{label} must be at least {min}{unit}."),
                (None, Some(max)) => format!("{label} must be at most {max}{unit}."),
                (None, None) => format!("{label} must be a number."),
            }
        }
        ParamIssueKind::Step { step } => {
            format!("{label} must follow a step of {}.", millimetres_trimmed(*step))
        }
        ParamIssueKind::NotAChoice => format!("That is not one of {label}'s choices."),
        ParamIssueKind::NotAValue => format!("That is not a value for {label}."),
        ParamIssueKind::Locked { reason } => lock_text(reason),
    }
}

/// Why a parameter is locked.
pub(crate) fn lock_text(reason: &LockReason) -> String {
    match reason {
        LockReason::NoStock => "The setup has no stock.".to_owned(),
        LockReason::NoAnchors => "Centering needs the stored anchors of the setup's machine.".to_owned(),
        LockReason::WorkOffsetForced(why) => why.clone(),
        LockReason::NoTool => "Choose a tool first.".to_owned(),
    }
}

/// Why the system's notifications do not reach the user, as a sentence.
fn notification_text(reason: &NotificationReason) -> String {
    match reason {
        NotificationReason::Disabled => "Notifications are disabled in macOS.".to_owned(),
        NotificationReason::AlertsDisabled => "Notification banners are disabled in macOS.".to_owned(),
        NotificationReason::PermissionFailed => "Notification permission could not be requested.".to_owned(),
        NotificationReason::SettingsNotOpened { error } => {
            format!("Notification settings could not open: {error}")
        }
    }
}
