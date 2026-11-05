//! The run checklist (P03): the checks from the same evaluation that gates Run.

use openspindle_app::{AppState, CheckId, CheckStatus, RunCheck, RunFix, run_checklist};

use super::action;
use super::reason_words::reason_text;
use crate::icon::IconId;
use crate::vm::{ActionVm, IssueVm, ItemRowVm, JobChecklistVm, Severity};

pub(super) fn vm(state: &AppState) -> JobChecklistVm {
    let checklist = run_checklist(state);
    JobChecklistVm { checks: checklist.checks.iter().map(|check| check_vm(state, check)).collect() }
}

/// A check as the checklist names it.
fn label(check: CheckId) -> &'static str {
    match check {
        CheckId::Device => "Connection",
        CheckId::Program => "Program",
        CheckId::Tools => "Tools",
        CheckId::Operations => "Operations",
        CheckId::DesignRules => "Design Rules",
        CheckId::Setup => "Setup",
        CheckId::Transfer => "Transfer",
        CheckId::Machine => "Machine",
    }
}

fn check_vm(state: &AppState, check: &RunCheck) -> ItemRowVm {
    let (icon, status, severity) = match (check.status, check.warning) {
        (CheckStatus::Pass, true) => (Severity::Warning.icon(), "Warning", Severity::Warning),
        (CheckStatus::Pass, false) => (IconId::CircleCheck, "Passed", Severity::Success),
        (CheckStatus::Fail, _) => (IconId::CircleX, "Failed", Severity::Error),
        (CheckStatus::Pending, _) => (IconId::CircleDashed, "Pending", Severity::Info),
    };
    let mut issues: Vec<IssueVm> = Vec::new();
    if let Some(reason) = &check.reason {
        issues.push(IssueVm::new(severity, reason_text(reason)));
    }
    issues.extend(check.issues.iter().map(|issue| {
        IssueVm::new(issue.level.into(), reason_text(&issue.problem))
            .with_suggestion(issue.suggestion.clone())
    }));
    let fix = check.fix.as_ref().map(|fix| fix_vm(state, fix));
    let mut row = ItemRowVm::new(check.id.key(), label(check.id)).with_mark(icon, status);
    // The fix is the button of the first line it resolves; a check without lines opens it.
    match (fix, issues.first_mut()) {
        (Some(fix), Some(first)) => first.actions.push(fix),
        (Some(fix), None) => row = row.with_open(fix),
        (None, _) => {}
    }
    row.with_issues(issues)
}

/// A fix's button: the first of its commands as the action (whose availability gates it, and
/// says while it is under way), the rest after it.
fn fix_vm(state: &AppState, fix: &RunFix) -> ActionVm {
    let (first, then) = fix.commands();
    let mut action = match fix {
        RunFix::ReadAnchors { .. } => action(state, "Read Anchors", first).with_icon(IconId::Waypoints),
        RunFix::OpenDevice => action(state, "Open Machine", first),
        RunFix::OpenPrepare | RunFix::DesignRules { .. } => action(state, "Show in Prepare", first),
        RunFix::OpenOperation(_) => action(state, "Open Operation", first),
        RunFix::AssignTool => action(state, "Assign Tool", first),
        RunFix::HeightMap => action(state, "Show Height Map", first),
    };
    action.then.extend(then);
    action
}
