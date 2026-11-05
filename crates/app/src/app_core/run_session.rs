//! The run session: the setup, its tools and its plan as Run sent them, the tool-change and
//! pause prompts, and the height map review's read.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::{JobPhase, JobState, PauseReason, ProjectReason, WaitReason};

use crate::state::RunSession;

impl Core {
    /// Keeps the selected setup, the library tools its table names and `data` as the run `id`
    /// sends them.
    pub(super) fn begin_session(&mut self, id: &str, data: &Arc<ToolpathData>, start_line: Option<u64>) {
        let outline = &self.state.workspace.outline;
        let Some(plate) = outline.selected_setup() else {
            self.state.job.session = None;
            return;
        };
        let tools = outline
            .tools
            .iter()
            .filter(|tool| plate.tools.iter().any(|entry| entry.tool.as_deref() == Some(tool.id.as_str())))
            .cloned()
            .collect();
        self.state.job.session = Some(RunSession {
            id: id.to_owned(),
            setup: plate.clone(),
            tools,
            data: data.clone(),
            start_line,
            review_claimed: None,
            review: None,
        });
    }

    /// Follows the machine's snapshot: forgets a dismissed tool change once the job no longer
    /// waits for it, drops the session once the machine reports another job, and reads the
    /// height map once as the job enters a height map review pause.
    pub(super) fn snapshot_changed(&mut self) {
        let job = self.state.machine.snapshot.job.as_ref();
        // A dismissed tool-change dialog stays closed only while the job waits at that change:
        // the machine may report no line, so the next change would look the same.
        let waiting_tool =
            job.and_then(|job| job.wait.as_ref()).is_some_and(|wait| wait.reason == WaitReason::ToolChange);
        if !waiting_tool {
            self.state.job.prompt_dismissed = None;
        }
        let Some(job) = job else { return };
        let Some(session) = self.state.job.session.as_mut() else { return };
        if session.id != job.id {
            self.state.job.session = None;
            return;
        }
        let Some((key, since)) = review_pause(job, &session.data) else { return };
        if session.review_claimed.as_deref() == Some(key.as_str()) {
            // Reviews the map once it is read during this pause, once per map.
            let device =
                self.state.machine.snapshot.connection.device.as_ref().map(|device| device.machine_id());
            let map = self
                .state
                .workspace
                .outline
                .height_maps
                .iter()
                .find(|stored| Some(&stored.device_id) == device.as_ref() && stored.map.received_at >= since)
                .map(|stored| &stored.map);
            if let Some(map) = map
                && session.review.as_ref().is_none_or(|(at, _)| *at != map.received_at)
            {
                let analysis = self.services.workspace.analyze_height_map(map, None);
                session.review = analysis.map(|analysis| (map.received_at, analysis));
            }
            return;
        }
        // Claimed before it is sent: a refusal or a failure is never read again for this pause.
        session.review_claimed = Some(key);
        // The window's own read, as the review step's: it reads and moves nothing, and goes
        // through availability and the in-flight gate as any other.
        self.execute(Command::Machine(MachineCmd::ReadHeightMap), Origin::User);
    }

    /// Closes the tool-change dialog of the wait the job is in; the toolbar's Confirm installed
    /// stays, and the dialog stays closed while the job waits there.
    pub(super) fn dismiss_prompt(&mut self) {
        let waiting = self.state.machine.snapshot.job.as_ref().and_then(|job| {
            let wait = job.wait.as_ref().filter(|wait| wait.reason == WaitReason::ToolChange)?;
            Some((job.id.clone(), wait.line))
        });
        match waiting {
            Some(key) => self.state.job.prompt_dismissed = Some(key),
            None => self.refuse_with(ProjectReason::NoToolChange),
        }
    }
}

/// The key of the height map review pause the job waits at (`pauseKey`) and when it began, if it
/// waits at one: the
/// latest compiled pause at or before the reported line + 1, unless a pause of the NC's own lies
/// between (`pausePointAt`).
fn review_pause(job: &JobState, data: &ToolpathData) -> Option<(String, f64)> {
    let wait = job.wait.as_ref().filter(|wait| wait.reason == WaitReason::ProgramPause)?;
    if job.phase != JobPhase::Paused {
        return None;
    }
    let line = wait.line?;
    let point = data.pause_points.iter().take_while(|point| u64::from(point.line) <= line + 1).last()?;
    let other =
        job.program.pause_lines.iter().any(|&pause| pause > u64::from(point.line) && pause <= line + 1);
    (!other && point.reason == PauseReason::Review)
        .then(|| (format!("{}:{line}:{}", job.id, wait.since), wait.since))
}
