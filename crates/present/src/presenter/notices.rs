//! Notices (P06): each with its level's icon, its description and button, a spinner while work
//! is under way and its expiry; and the error report and load issues dialogs.

use openspindle_app::{AppState, Command, HelpCmd, Notice, ReportCmd, ShellCmd};
use openspindle_ports::host::StoredDoc;

use super::reason_words::reason_text;
use super::{action, shell};
use crate::vm::{ErrorReportVm, HeaderVm, IssueVm, ItemRowVm, LoadIssuesVm, MediaVm, NoticeVm, Severity};

pub(super) fn vm(state: &AppState, notice: &Notice) -> NoticeVm {
    let dismiss = action(state, "Dismiss", shell(ShellCmd::DismissNotice(notice.id)));
    let button = notice.action.as_ref().map(|command| {
        // Without a label of its own, the button is named as the catalog names its command.
        let label = notice.action_label.clone().unwrap_or_else(|| command.label().to_owned());
        let button = action(state, label, command.clone());
        // Its click dismisses the notice too, where it can be.
        match dismiss.enabled() {
            true => button.then(dismiss.command.clone()),
            false => button,
        }
    });
    NoticeVm {
        id: notice.id,
        severity: notice.level.into(),
        message: reason_text(&notice.message),
        description: notice.description.as_ref().map(reason_text),
        action: button,
        loading: notice.loading,
        expires_after: notice.expires_after,
        dismiss,
    }
}

pub(super) fn error_report_dialog(state: &AppState, error_id: &str) -> ErrorReportVm {
    let reports = &state.reports;
    let report = reports.reports.iter().find(|report| report.id == error_id);
    let sending = reports.sending.as_deref() == Some(error_id);
    // Send only for a report that waits for the user (a build that reports), or went.
    let send = report.filter(|report| report.held || report.sent || sending).map(|report| {
        let label = match report.sent {
            true => "Report Sent",
            false => "Send Report",
        };
        action(state, label, Command::Report(ReportCmd::Send(error_id.to_owned())))
    });
    ErrorReportVm {
        header: HeaderVm::new("Error Report")
            .with_media(MediaVm::Icon(Severity::Error.icon()))
            .with_description(report.map(|report| report.title.clone()).unwrap_or_default()),
        error_id_label: "Error ID",
        error_id: error_id.to_owned(),
        copy: "Copy",
        copied: "Copied",
        download_log: action(state, "Export Log", Command::Help(HelpCmd::ExportLog(None))),
        open_issue: action(
            state,
            "Open GitHub Issue",
            Command::Report(ReportCmd::OpenIssue(error_id.to_owned())),
        ),
        send,
        close: action(state, crate::vm::CLOSE, shell(ShellCmd::CloseDialog)),
    }
}

pub(super) fn load_issues_dialog(state: &AppState) -> LoadIssuesVm {
    let issues = &state.libraries.issues;
    let mut documents: Vec<ItemRowVm> = Vec::new();
    for issue in issues {
        let title = match issue.doc {
            StoredDoc::ToolLibrary => "Tool Library",
            StoredDoc::MaterialLibrary => "Materials Library",
            StoredDoc::DeviceProfiles => "Machine Profiles",
        };
        let line = match &issue.backup {
            Some(backup) => format!("{} Backed up as {backup}.", issue.message),
            None => issue.message.clone(),
        };
        let problem = IssueVm::new(Severity::Warning, line);
        match documents.iter_mut().find(|document| document.title == title) {
            Some(document) => document.issues.push(problem),
            None => documents.push(ItemRowVm::new(title, title).with_issues(vec![problem])),
        }
    }
    LoadIssuesVm {
        header: HeaderVm::new("Restore Failed").with_media(MediaVm::Icon(Severity::Warning.icon())),
        documents,
        close: action(state, crate::vm::CLOSE, shell(ShellCmd::CloseDialog)),
    }
}
