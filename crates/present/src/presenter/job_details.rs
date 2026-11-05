//! The Job page's details column (P03): the device card, the toolbar and the setup it is about,
//! with the checklist, stages and Save as anchor from their own builders.

use std::sync::Arc;

use openspindle_app::{AppState, Command, JobCmd, keepable_tool, start_line};

use super::{action, anchors, device_card, diagnosis, job_checklist, job_stages, job_toolbar};
use crate::format::time_of_day;
use crate::vm::{
    FieldKindVm, FieldVm, IssueVm, JobDetailsVm, JobSummaryVm, NumberFieldVm, NumberTarget, ToggleVm,
};

pub(super) fn vm(state: &AppState, diagnostics: Arc<Vec<IssueVm>>) -> JobDetailsVm {
    let snapshot = &state.machine.snapshot;
    // The checks stand before a job; once the machine has one, its stages show it until Dismiss.
    let checklist = match snapshot.job {
        None => Some(job_checklist::vm(state)),
        Some(_) => None,
    };
    JobDetailsVm {
        device: device_card::vm(state),
        diagnosis: diagnosis::vm(state),
        toolbar: job_toolbar::vm(state),
        summary: summary(state),
        checklist,
        stages: job_stages::vm(state),
        save_anchor: anchors::job(state),
        diagnostics,
    }
}

/// The setup the tab is about: the selected one before a job, the one this window ran during
/// it, or only the job's name for a job started elsewhere.
fn summary(state: &AppState) -> JobSummaryVm {
    let outline = &state.workspace.outline;
    let Some(job) = state.machine.snapshot.job.as_ref() else {
        let plate = outline.selected_setup();
        let title = plate.map_or_else(|| "Select Setup".to_owned(), |plate| plate.label.clone());
        let accessories = plate.map(|plate| super::inspector_setup::accessories(state, plate));
        return JobSummaryVm {
            title,
            description: None,
            start_line: start_field(state),
            keep_tool: keep_tool(state),
            accessories,
        };
    };
    // This window's run, as it was sent: edits since leave its label as it was.
    let session = state.job.session.as_ref().filter(|session| session.id == job.id);
    match session {
        Some(session) => JobSummaryVm {
            title: session.setup.label.clone(),
            description: Some(format!("Started {}", time_of_day(job.started_at))),
            start_line: None,
            keep_tool: None,
            accessories: None,
        },
        None => JobSummaryVm {
            title: job.name.clone(),
            description: None,
            start_line: None,
            keep_tool: None,
            accessories: None,
        },
    }
}

/// The line Run starts from, for a program that is ready. Empty, it starts from the first.
fn start_field(state: &AppState) -> Option<FieldVm> {
    let data = state.selected_toolpath()?.ready()?;
    let lines = data.program.lines().count() as f64;
    let number = NumberFieldVm::new("Start Line", start_line(state).map(|line| line as f64), NumberTarget::StartLine)
        .with_placeholder("Line Number")
        .with_hint(Some("The machine changes to the line's tool, starts the spindle and comes down to where the line before ended."))
        .with_range(Some((1.0, lines)))
        .with_problems("Enter a line of the program.", "Enter a line of the program.")
        .whole(true)
        .optional(true);
    Some(FieldVm::new(FieldKindVm::Number(number)))
}

/// Skip First Tool Change, offered while the machine holds the program's first tool.
fn keep_tool(state: &AppState) -> Option<ToggleVm> {
    let tool = keepable_tool(state)?;
    let kept = state.job.keep_tool;
    let label = "Skip First Tool Change";
    Some(ToggleVm {
        hint: Some(format!("Tool in the spindle: T{tool}")),
        label: label.to_owned(),
        on: Some(kept),
        action: action(state, label, Command::Job(JobCmd::KeepTool(!kept))),
    })
}
