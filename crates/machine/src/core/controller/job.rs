//! The job: preparing its program, running it, playing its later parts, and following what the
//! machine reports of it until it ends.

use std::rc::Rc;
use std::sync::Arc;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::job::{PrepareResult, RunRequest};
use openspindle_machine_contract::snapshot::{ActivityKind, MachineSnapshot};

use crate::core::errors::{MachineError, MachineErrorCode, MachineResult};
use crate::core::job_execution::{Failed, JobExecution, NextPart};
use crate::core::operations::configuration::TransferCancel;
use crate::core::operations::job_runner::{
    JobEvent, JobEvents, SharedTracker, part_path, play_next_part, prepare_and_start,
};
use crate::firmware::adapter::{CompletionUpdate, Line, prepare_result, start_result};

use super::MachineController;

const MAX_REMEMBERED_RUNS: usize = 128;
/// Prepared programs kept for their source: the Job tab checks its program whenever it opens.
const PREPARED_KEPT: usize = 4;

pub(super) type Prepared = Shared<LocalBoxFuture<'static, Result<Arc<PrepareResult>, String>>>;

impl MachineController {
    /// The normalized program this firmware would execute, or why it cannot.
    pub async fn prepare(
        self: &Rc<Self>,
        source: Arc<str>,
        start_line: Option<u64>,
    ) -> MachineResult<Arc<PrepareResult>> {
        if source.len() > openspindle_machine_contract::job::RUN_PROGRAM_BYTES * 2 {
            return Err(MachineError::new(MachineErrorCode::Invalid, "The program is too large."));
        }
        let prepared = self
            .prepared_for(source)
            .await
            .map_err(|error| MachineError::new(MachineErrorCode::Invalid, error))?;
        self.started_at(prepared, start_line).await
    }

    /// The prepared program as it plays from `line`, on a blocking thread as preparing is.
    async fn started_at(
        &self,
        prepared: Arc<PrepareResult>,
        line: Option<u64>,
    ) -> MachineResult<Arc<PrepareResult>> {
        let Some(line) = line else { return Ok(prepared) };
        let adapter = self.adapter;
        tokio::task::spawn_blocking(move || Arc::new(start_result(adapter, &prepared, line)))
            .await
            .map_err(|_| MachineError::new(MachineErrorCode::Invalid, "Preparing the program failed."))
    }

    /// Prepares a source once, on a blocking thread: a long program takes most of a second,
    /// which on this loop would hold up status polling and Stop. Callers asking while it
    /// prepares share it, the last few results are kept by their source, and the running job's
    /// program is never prepared again while the job lasts.
    fn prepared_for(self: &Rc<Self>, source: Arc<str>) -> Prepared {
        let running = self.state.borrow().job.as_ref().and_then(|job| job.program_for(&source));
        if let Some(program) = running {
            let result = Arc::new(PrepareResult::prepared((*program).clone()));
            return async move { Ok(result) }.boxed_local().shared();
        }
        let kept = {
            let state = self.state.borrow();
            state.prepared.iter().find(|(kept, _)| **kept == *source).map(|(_, result)| result.clone())
        };
        let fresh = kept.is_none();
        let result = kept.unwrap_or_else(|| self.prepare_program(source.clone()));
        {
            let mut state = self.state.borrow_mut();
            state.prepared.retain(|(kept, _)| **kept != *source);
            state.prepared.insert(0, (source.clone(), result.clone()));
            state.prepared.truncate(PREPARED_KEPT);
        }
        // Preparing that failed is not the program's answer: the next request tries again.
        if fresh {
            let controller = self.me.clone();
            let watched = result.clone();
            tokio::task::spawn_local(async move {
                if watched.await.is_err()
                    && let Some(controller) = controller.upgrade()
                {
                    controller.state.borrow_mut().prepared.retain(|(kept, _)| **kept != *source);
                }
            });
        }
        result
    }

    fn prepare_program(&self, source: Arc<str>) -> Prepared {
        let adapter = self.adapter;
        async move {
            tokio::task::spawn_blocking(move || Arc::new(prepare_result(adapter, &source)))
                .await
                .map_err(|_| "Preparing the program failed.".to_owned())
        }
        .boxed_local()
        .shared()
    }

    pub async fn run(self: &Rc<Self>, request: RunRequest) -> MachineResult<Arc<MachineSnapshot>> {
        request.validate().map_err(|invalid| MachineError::new(MachineErrorCode::Invalid, invalid.0))?;
        self.refuse_used_run(&request.id)?;
        // Refused at once when the machine would not take it, before the program is prepared.
        self.admit_now(AdmissionRequest::Operation(Operation::Run))?;
        let prepared = self
            .prepared_for(Arc::from(request.source.as_str()))
            .await
            .map_err(|error| MachineError::new(MachineErrorCode::Invalid, error))?;
        let prepared = self.started_at(prepared, request.start_line).await?;
        let program = match &*prepared {
            PrepareResult::Prepared { program, .. } => program.clone(),
            PrepareResult::Refused { error, .. } => {
                return Err(MachineError::new(MachineErrorCode::Invalid, error.clone()));
            }
        };
        // Asked again: other requests, and the machine, went on while the program was prepared.
        self.refuse_used_run(&request.id)?;
        self.admit_now(AdmissionRequest::Operation(Operation::Run))?;
        self.remember_run(&request.id);
        let path = part_path(self.adapter, &request.id, 0, program.info.parts().len());
        let request = Rc::new(request);
        let program = Rc::new(program);
        let job = JobExecution::preparing(request.clone(), program.clone(), path, self.now());
        self.state.borrow_mut().job = Some(job);
        self.publish();
        let events = self.job_events();
        let label = format!("Starting {}", request.name);
        let started = self
            .operate(ActivityKind::Run, &label, move |context| async move {
                prepare_and_start(&context, &request, &program, &events).await
            })
            .await;
        if let Err(error) = started {
            self.fail_job(&error);
            return Err(error);
        }
        Ok(self.snapshot())
    }

    /// Where the job runner tells this controller what it did.
    fn job_events(&self) -> JobEvents {
        let controller = self.me.clone();
        Rc::new(move |event| {
            if let Some(controller) = controller.upgrade() {
                controller.on_job_event(event);
            }
        })
    }

    /// Applies what the runner did to the job, and publishes what the snapshot shows of it.
    fn on_job_event(&self, event: JobEvent) {
        match event {
            JobEvent::Sending { part, path } => {
                self.change_job(|job| job.sending(part, path));
            }
            JobEvent::Transfer { stage, transfer } => {
                self.change_job(|job| job.transferring(stage, transfer));
            }
            JobEvent::Transferring(protocol) => {
                self.state.borrow_mut().transfer = protocol.map(|protocol| {
                    Rc::new(move || {
                        protocol.try_borrow_mut().map_or_else(|_| vec![], |mut protocol| protocol.cancel())
                    }) as TransferCancel
                });
            }
            JobEvent::BedCleanBefore(before) => {
                if let Some(job) = self.state.borrow_mut().job.as_mut() {
                    job.bed_clean_before(before);
                }
            }
            JobEvent::Playing { part, path, bed_clean, tracker } => {
                self.change_job(|job| job.playing(part, path, bed_clean, tracker));
                if let Some(session) = self.session() {
                    session.set_fast_polling(true);
                }
            }
        }
    }

    /// Plays the next part of a program sent as parts once the one before it completed, unless
    /// another operation holds the machine: its end continues the job. The part goes to this
    /// one start; if it does not start, the job ends and the part is never tried again.
    pub(super) fn continue_parts(&self) {
        let NextPart { tracker, request, bed_clean_before } = {
            let state = self.state.borrow();
            let Some(next) = state.job.as_ref().and_then(JobExecution::next_part) else { return };
            if state.activity.is_some() || !next.tracker.borrow().awaiting_next() {
                return;
            }
            next
        };
        if self.ready_session().is_none() {
            return;
        }
        let Some(index) = tracker.borrow_mut().claim_next() else { return };
        let count = tracker.borrow().parts().len();
        let failure = move |error: &MachineError| {
            format!("Part {} of {count} did not start: {}", index + 1, error.message)
        };
        self.trace.trace_note(&format!("Job {}: part {index} of {count} completed", request.id));
        let Some(controller) = self.rc() else { return };
        let events = self.job_events();
        let label = format!("Starting part {} of {count}", index + 1);
        tokio::task::spawn_local(async move {
            let started = controller
                .operate(ActivityKind::Run, &label, {
                    let tracker = tracker.clone();
                    move |context| async move {
                        let played =
                            play_next_part(&context, &request, bed_clean_before, &tracker, index, &events)
                                .await;
                        if let Err(error) = &played {
                            // Settled before the operation ends, whose end looks for a part to start.
                            tracker.borrow_mut().failed_to_start(failure(error));
                        }
                        played
                    }
                })
                .await;
            // The code decides how the job ends: Stop's cancellation is the tracker's to settle.
            if let Err(error) = started {
                controller.fail_job(&MachineError::new(error.code, failure(&error)));
            }
        });
    }

    /// Clears a finished job from the snapshot.
    pub fn dismiss_job(&self) -> Arc<MachineSnapshot> {
        let finished = self.state.borrow().job.as_ref().is_some_and(JobExecution::dismissable);
        if finished {
            self.state.borrow_mut().job = None;
            self.publish();
        }
        self.snapshot()
    }

    pub(super) fn on_line(&self, link: u64, line: &Line) {
        if !self.is_current(link) {
            return;
        }
        let tracker = self.tracker();
        let Some(tracker) = tracker else { return };
        if !tracker.borrow().streaming() {
            return;
        }
        if self.plays_another_file(line) || self.drops_line(line) {
            return;
        }
        let telemetry = self.session().and_then(|session| session.telemetry());
        let update = tracker.borrow_mut().line(line, telemetry.as_ref());
        self.apply_tracker(update);
    }

    pub(super) fn on_tick(&self, link: u64, now: f64) {
        if !self.is_current(link) {
            return;
        }
        let tracker = self.tracker();
        if let Some(tracker) = tracker {
            let update = tracker.borrow_mut().tick(now);
            self.apply_tracker(update);
        }
    }

    /// The tracker following the job's program, cloned to be called outside the state's
    /// borrow.
    pub(super) fn tracker(&self) -> Option<SharedTracker> {
        self.state.borrow().job.as_ref().and_then(JobExecution::tracker).cloned()
    }

    /// Applies a runner's fact to the job, and publishes it.
    fn change_job(&self, change: impl FnOnce(&mut JobExecution)) {
        {
            let mut state = self.state.borrow_mut();
            let Some(job) = state.job.as_mut() else { return };
            change(job);
        }
        self.publish();
    }

    pub(super) fn apply_tracker(&self, update: CompletionUpdate) {
        let now = self.now();
        let (id, followed) = {
            let mut state = self.state.borrow_mut();
            let Some(job) = state.job.as_mut() else { return };
            let followed = job.follow(&update, now);
            (job.state().id.clone(), followed)
        };
        if followed.to != followed.from {
            self.trace.trace_note(&format!("Job {id}: {} → {}", followed.from.name(), followed.to.name()));
        }
        if let Some(session) = self.session() {
            session.set_fast_polling(followed.fast_polling);
        }
        if followed.ended {
            self.schedule_deferred();
        } else {
            self.continue_parts();
        }
        self.publish();
    }

    fn fail_job(&self, error: &MachineError) {
        let now = self.now();
        let (id, failed) = {
            let mut state = self.state.borrow_mut();
            let Some(job) = state.job.as_mut() else { return };
            let failed = job.fail(error, now);
            (job.state().id.clone(), failed)
        };
        match failed {
            Failed::AlreadyOver | Failed::Tracked { changed: false } => {}
            Failed::Tracked { changed: true } => self.publish(),
            Failed::Ended { from, to } => {
                if let Some(session) = self.session() {
                    session.set_fast_polling(false);
                }
                self.trace.trace_note(&format!(
                    "Job {id}: {} → {} ({})",
                    from.name(),
                    to.name(),
                    error.message
                ));
                self.publish();
            }
        }
    }

    /// The machine plays another file than the part it was sent: the start fails, and the
    /// machine is stopped as by Stop.
    fn plays_another_file(&self, line: &Line) -> bool {
        let Some(size) = self.adapter.job().played_file_size(&line.text) else { return false };
        let error = self.state.borrow().job.as_ref().and_then(|job| job.plays_another_file(size));
        let Some(error) = error else { return false };
        self.halt_job(error);
        true
    }

    /// The machine left out a line of the file it plays: the job fails, and the machine is
    /// stopped as by Stop.
    fn drops_line(&self, line: &Line) -> bool {
        let Some(dropped) = self.adapter.job().dropped_line(&line.text) else { return false };
        let error = self.state.borrow().job.as_ref().and_then(|job| job.dropped_line(dropped));
        let Some(error) = error else { return false };
        self.halt_job(error);
        true
    }

    /// Fails the job with `error`, a start still waiting for its part with it rather than Stop's,
    /// and stops the machine; an unconfirmed Stop sets the lockout, which the snapshot shows.
    fn halt_job(&self, error: MachineError) {
        let running = self
            .state
            .borrow()
            .activity
            .as_ref()
            .filter(|activity| activity.activity.kind == ActivityKind::Run)
            .map(|activity| activity.controller.clone());
        if let Some(controller) = running {
            controller.abort(error.clone());
        }
        self.fail_job(&error);
        if let Some(controller) = self.rc() {
            tokio::task::spawn_local(async move {
                let _ = controller.stop().await;
            });
        }
    }

    fn refuse_used_run(&self, id: &str) -> MachineResult<()> {
        if self.state.borrow().used_run_ids.iter().any(|used| used == id) {
            return Err(MachineError::new(
                MachineErrorCode::Invalid,
                "This Run request was already used. Review the machine and start a new Run; it is never replayed.",
            ));
        }
        Ok(())
    }

    fn remember_run(&self, id: &str) {
        let mut state = self.state.borrow_mut();
        state.used_run_ids.push_back(id.to_owned());
        if state.used_run_ids.len() > MAX_REMEMBERED_RUNS {
            state.used_run_ids.pop_front();
        }
    }
}
