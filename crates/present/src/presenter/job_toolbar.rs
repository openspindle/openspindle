//! The Job toolbar (P03): Run before a job; Pause, Resume or Tool Installed during one; Clear Job
//! once it ended. Stop is the header's.

use openspindle_app::{AppState, Command, JobCmd, MachineCmd, start_line};
use openspindle_ports::{DisconnectRequest, JobPhase, JobState, MachineCommand, WaitReason};

use super::job_prompts::TOOL_INSTALLED;
use super::{action, machine};
use crate::icon::IconId;
use crate::vm::{ActionVm, JobToolbarVm};

/// Takes a job that did not finish up again from the line the machine last reported, for a job
/// this window ran of the program still selected. A job that completed needs none.
fn resume(state: &AppState, job: &JobState) -> Option<ActionVm> {
    if job.phase == JobPhase::Completed {
        return None;
    }
    let session = state.job.session.as_ref().filter(|session| session.id == job.id)?;
    // Before its first line a job reports the line above it, which it never played.
    let line = job.progress.as_ref()?.line.max(session.start_line.unwrap_or(0));
    // A contact routine can only report a complete set of measurements.
    let line = session
        .data
        .operations
        .iter()
        .find(|span| span.contacts && u64::from(span.first_line) <= line && line <= u64::from(span.last_line))
        .map_or(line, |span| u64::from(span.first_line));
    if line < 2 || !openspindle_app::can_resume(state, &job.id) {
        return None;
    }
    Some(action(state, format!("Resume from Line {line}"), Command::Job(JobCmd::ResumeFrom(line))))
}

pub(super) fn vm(state: &AppState) -> JobToolbarVm {
    let snapshot = &state.machine.snapshot;
    let Some(job) = snapshot.job.as_ref() else {
        let label =
            start_line(state).map_or_else(|| "Run".to_owned(), |line| format!("Run from Line {line}"));
        let run = action(state, label, Command::Machine(MachineCmd::Run));
        return JobToolbarVm { primary: Some(run.with_icon(IconId::Play)), secondary: Vec::new() };
    };
    let atc = snapshot.features.is_some_and(|features| features.atc);
    let command = |label: &str, command: MachineCommand, icon: IconId| {
        action(state, label, machine(command)).with_icon(icon)
    };
    let pause = || JobToolbarVm {
        primary: None,
        secondary: vec![command("Pause", MachineCommand::Pause, IconId::Pause)],
    };
    let waiting = |action: ActionVm| JobToolbarVm { primary: Some(action), secondary: Vec::new() };
    match job.phase {
        // A program sent as parts keeps running while its next part starts.
        JobPhase::Starting if job.progress.is_some() => pause(),
        JobPhase::Preparing
        | JobPhase::Uploading
        | JobPhase::Verifying
        | JobPhase::Starting
        | JobPhase::Finishing
        | JobPhase::Cleaning => JobToolbarVm { primary: None, secondary: Vec::new() },
        JobPhase::Running => pause(),
        JobPhase::Reconnecting => {
            let request = DisconnectRequest { confirmed: Some(true) };
            let give_up =
                action(state, "Stop Reconnecting", Command::Machine(MachineCmd::Disconnect(request)));
            JobToolbarVm { primary: None, secondary: vec![give_up] }
        }
        JobPhase::Paused => match job.wait.as_ref().map(|wait| wait.reason) {
            // On tool-changer machines, confirming would loosen the tool instead.
            Some(WaitReason::ToolChange) if atc => JobToolbarVm { primary: None, secondary: Vec::new() },
            Some(WaitReason::ToolChange) => {
                waiting(command(TOOL_INSTALLED, MachineCommand::ConfirmToolChange, IconId::Play))
            }
            _ => waiting(command("Resume", MachineCommand::Resume, IconId::Play)),
        },
        JobPhase::Completed
        | JobPhase::Stopped
        | JobPhase::Failed
        | JobPhase::Unverified
        | JobPhase::Lost => {
            let clear = action(state, "Clear Job", Command::Machine(MachineCmd::DismissJob));
            JobToolbarVm { primary: None, secondary: resume(state, job).into_iter().chain([clear]).collect() }
        }
    }
}
