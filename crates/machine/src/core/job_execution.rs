//! The job the controller runs: its state as snapshots show it and, while it lasts, what its
//! later parts play with. Only the transitions below change it; the controller applies them
//! and publishes.

use std::rc::Rc;

use openspindle_machine_contract::job::{
    JobFault, JobMeasurement, JobPhase, JobState, JobTransfer, PreparedProgram, RunRequest, program_line_of,
};

use crate::firmware::adapter::{CompletionUpdate, TransferStage};

use super::errors::{MachineError, MachineErrorCode};
use super::operations::job_runner::SharedTracker;

/// A job, from its preparation until another replaces it or it is dismissed.
pub(crate) struct JobExecution {
    state: JobState,
    live: Option<Live>,
    /// The program's operations whose probing reports contacts, in program order
    /// (`RunRequest::contacts`), which its contacts are named after.
    contacts: Vec<String>,
}

/// What the job's later parts play with, until it ends.
struct Live {
    request: Rc<RunRequest>,
    program: Rc<PreparedProgram>,
    /// The bed cleaning the machine was set to before the run, which its last part restores.
    bed_clean_before: Option<bool>,
    /// From the first play on, it follows the program.
    tracker: Option<SharedTracker>,
}

/// What following the tracker did to the job.
pub(crate) struct Followed {
    pub from: JobPhase,
    pub to: JobPhase,
    /// The job ended: nothing follows it any more.
    pub ended: bool,
    /// Status is polled fast so the program's start, pauses and end are not missed.
    pub fast_polling: bool,
}

/// What a failure did to the job.
pub(crate) enum Failed {
    /// After play the tracker keeps following the program: Stop or the machine settles it.
    /// `changed`: an unverified start marked the job overdue.
    Tracked {
        changed: bool,
    },
    Ended {
        from: JobPhase,
        to: JobPhase,
    },
    AlreadyOver,
}

/// What the next part of a program sent as parts plays with.
pub(crate) struct NextPart {
    pub tracker: SharedTracker,
    pub request: Rc<RunRequest>,
    pub bed_clean_before: Option<bool>,
}

impl JobExecution {
    /// A run whose program is about to go to the machine as `path`.
    pub(crate) fn preparing(
        request: Rc<RunRequest>,
        program: Rc<PreparedProgram>,
        path: String,
        now: f64,
    ) -> Self {
        let total_bytes = program.info.parts().first().map_or(0, |part| part.bytes);
        let state = JobState {
            id: request.id.clone(),
            name: request.name.clone(),
            path,
            phase: JobPhase::Preparing,
            program: program.info.clone(),
            part: 0,
            transfer: JobTransfer { uploaded_bytes: 0, verified_bytes: 0, total_bytes },
            progress: None,
            resumed_line: None,
            wait: None,
            faults: vec![],
            measurements: vec![],
            overdue: false,
            bed_clean: None,
            error: None,
            started_at: now,
            ended_at: None,
        };
        let contacts = request.contacts.clone();
        Self { state, live: Some(Live { request, program, bed_clean_before: None, tracker: None }), contacts }
    }

    // ── Runner facts ───────────────────────────────────────────────────────

    /// Part `part` goes to the machine as `path`.
    pub(crate) fn sending(&mut self, part: u32, path: String) {
        self.state.part = part;
        self.state.path = path;
    }

    pub(crate) fn transferring(&mut self, stage: TransferStage, transfer: JobTransfer) {
        self.state.phase = match stage {
            TransferStage::Upload => JobPhase::Uploading,
            TransferStage::Readback | TransferStage::Done => JobPhase::Verifying,
        };
        self.state.transfer = transfer;
    }

    pub(crate) fn bed_clean_before(&mut self, before: Option<bool>) {
        if let Some(live) = self.live.as_mut() {
            live.bed_clean_before = before;
        }
    }

    /// Part `part` was played from `path`; `tracker` follows it from here on.
    pub(crate) fn playing(
        &mut self,
        part: u32,
        path: String,
        bed_clean: Option<bool>,
        tracker: SharedTracker,
    ) {
        self.state.phase = JobPhase::Starting;
        self.state.part = part;
        self.state.path = path;
        self.state.bed_clean = bed_clean;
        if let Some(live) = self.live.as_mut() {
            live.tracker = Some(tracker);
        }
    }

    // ── Tracker and failures ───────────────────────────────────────────────

    /// Takes on what the tracker decided; a terminal phase ends the job.
    pub(crate) fn follow(&mut self, update: &CompletionUpdate, now: f64) -> Followed {
        let from = self.state.phase;
        let ended = update.phase.is_terminal();
        let part = self.tracker().map(|tracker| tracker.borrow().part());
        let job = &mut self.state;
        // A start's error stays until the tracker reports its own.
        let kept = match update.phase {
            JobPhase::Starting => job.error.take(),
            _ => None,
        };
        job.error = update.error.clone().or(kept);
        job.phase = update.phase;
        if let Some(part) = part {
            job.part = part;
        }
        job.progress = update.progress;
        job.resumed_line = update.resumed_line;
        job.wait = update.wait.clone();
        job.faults = update.faults.clone();
        job.measurements = update.measurements.clone();
        job.overdue = update.overdue;
        job.ended_at = ended.then(|| job.ended_at.unwrap_or(now));
        named_contacts(job, &self.contacts, update.phase == JobPhase::Completed);
        let fast = matches!(
            update.phase,
            JobPhase::Starting | JobPhase::Running | JobPhase::Finishing | JobPhase::Cleaning
        );
        if ended {
            self.live = None;
        }
        Followed { from, to: update.phase, ended, fast_polling: !ended && (fast || update.near_end) }
    }

    /// Ends the job with `error`: Stopped for a cancellation, Failed otherwise. Once played, a
    /// cancelled or unverified start leaves it to the tracker, as does anything while it reconnects.
    pub(crate) fn fail(&mut self, error: &MachineError, now: f64) -> Failed {
        if self.state.phase.is_terminal() {
            return Failed::AlreadyOver;
        }
        let stopped = error.is(MachineErrorCode::Cancelled);
        let unverified = error.is(MachineErrorCode::Unverified);
        let reconnecting = self.state.phase == JobPhase::Reconnecting;
        if self.tracker().is_some() && (stopped || unverified || reconnecting) {
            if unverified {
                self.state.error = Some(error.message.clone());
                self.state.overdue = true;
            }
            return Failed::Tracked { changed: unverified };
        }
        self.live = None;
        let from = self.state.phase;
        let to = if stopped { JobPhase::Stopped } else { JobPhase::Failed };
        self.state.phase = to;
        self.state.error = (!stopped).then(|| error.message.clone());
        self.state.ended_at = Some(now);
        Failed::Ended { from, to }
    }

    // ── Queries ────────────────────────────────────────────────────────────

    pub(crate) fn state(&self) -> &JobState {
        &self.state
    }

    /// Not ended: the machine may still be running its program.
    pub(crate) fn active(&self) -> bool {
        !self.state.phase.is_terminal()
    }

    /// Ended, so the snapshot may drop it.
    pub(crate) fn dismissable(&self) -> bool {
        self.state.phase.is_terminal()
    }

    /// The tracker following the program, from its first play until the job ends.
    pub(crate) fn tracker(&self) -> Option<&SharedTracker> {
        self.live.as_ref().and_then(|live| live.tracker.as_ref())
    }

    /// The tracker while a play waits for the machine to start it.
    pub(crate) fn starting_tracker(&self) -> Option<&SharedTracker> {
        self.tracker().filter(|_| self.state.phase == JobPhase::Starting)
    }

    /// The program the job plays, when it lasts and `source` is its program's.
    pub(crate) fn program_for(&self, source: &str) -> Option<Rc<PreparedProgram>> {
        self.live.as_ref().filter(|live| *live.request.source == *source).map(|live| live.program.clone())
    }

    /// A play names its file only by a checksum of the path, and the machine answers with the
    /// size of the file it was given. Another size than the part's while it starts means
    /// another file plays: the reason the start fails; None while no play waits to start, or
    /// for the part's own size.
    pub(crate) fn plays_another_file(&self, size: i64) -> Option<MachineError> {
        let tracker = self.starting_tracker()?.borrow();
        let part = tracker.part() as usize;
        let count = tracker.parts().len();
        let bytes = tracker.parts().get(part).map_or(0, |part| part.bytes);
        if i64::try_from(bytes).is_ok_and(|bytes| bytes == size) {
            return None;
        }
        let sent =
            if count == 1 { "the program".to_owned() } else { format!("part {} of {count}", part + 1) };
        Some(MachineError::new(
            MachineErrorCode::Rejected,
            format!(
                "The machine began playing a file of {size} bytes instead of the {bytes} bytes of {sent}: it finds the file to play by a checksum of its name, so another file on its card may be running. OpenSpindle sent Stop; check the machine before running again."
            ),
        ))
    }

    /// A machine that leaves out a line of the file it plays, as a Z1 does when the line does
    /// not fit its queue, plays on without it: what it runs is no longer the program sent, and
    /// the lines after may not be the ones it plays either. The reason the job fails, for the
    /// line `dropped` of the part playing; None while no tracker follows the job.
    pub(crate) fn dropped_line(&self, dropped: u64) -> Option<MachineError> {
        let tracker = self.tracker()?.borrow();
        let part = tracker.part() as usize;
        let at = tracker.parts().get(part).map_or(dropped, |part| program_line_of(part, dropped));
        Some(MachineError::new(
            MachineErrorCode::Rejected,
            format!(
                "The machine left out line {at} of the program as it read it, so it no longer runs the program sent. OpenSpindle sent Stop; check the machine before running again."
            ),
        ))
    }

    /// What the next part plays with, once a tracker follows the job.
    pub(crate) fn next_part(&self) -> Option<NextPart> {
        let live = self.live.as_ref()?;
        let tracker = live.tracker.clone()?;
        Some(NextPart { tracker, request: live.request.clone(), bed_clean_before: live.bed_clean_before })
    }
}

/// The job's contacts, each routine's named after the next of the program's operations that
/// report them (`contacts`), in order. A routine past the last of them stays unnamed, and a job
/// that completes with some of them unreported ends with too few: either is a fault the job
/// shows, never a guess.
fn named_contacts(job: &mut JobState, contacts: &[String], completed: bool) {
    let mut named = contacts.iter();
    let mut unnamed = None;
    for measurement in &mut job.measurements {
        let JobMeasurement::Contacts { operation, line, at, .. } = measurement else { continue };
        *operation = named.next().cloned();
        if operation.is_none() && unnamed.is_none() {
            unnamed = Some((*at, *line));
        }
    }
    if let Some((at, line)) = unnamed {
        job.faults.push(JobFault {
            at,
            line,
            message: "The machine reported probing contacts that no operation of the program reports."
                .to_owned(),
        });
    }
    let left = named.count();
    if completed && left > 0 {
        let at = job.ended_at.unwrap_or(job.started_at);
        let message = match left {
            1 => "One probing operation of the program reported no contacts.".to_owned(),
            _ => format!("{left} probing operations of the program reported no contacts."),
        };
        job.faults.push(JobFault { at, line: None, message });
    }
}
