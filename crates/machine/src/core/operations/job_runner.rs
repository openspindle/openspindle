//! Sends a program and starts it: upload, readback and play, then
//! each further part of a program sent as parts.

use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use md5::{Digest, Md5};
use openspindle_machine_contract::assists::{AssistMode, SetupAssists};
use openspindle_machine_contract::command_rules::{AdmissionRequest, Operation};
use openspindle_machine_contract::job::{JobPhase, JobTransfer, PreparedProgram, RunRequest, part_text};
use openspindle_machine_contract::telemetry::Telemetry;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::firmware::adapter::{
    AssistStep, FirmwareAdapter, LineKind, OutboundFrame, SettingStep, TransferProtocol, TransferStage,
    excerpt,
};

use super::super::abort::AbortController;
use super::super::errors::{
    MachineError, MachineErrorCode, MachineResult, connection_lost, refused, rejected,
};
use super::super::parted_completion::PartedCompletion;
use super::super::ports::{duration_ms, sleep_ms};
use super::super::session::{ReplyEvent, ReplyOptions, ReplyVerdict};
use super::super::telemetry_store::StatusWait;
use super::context::{OperationContext, fresh_status, require_admission};

const STEP_MS: f64 = 10_000.0;
/// Silence in a transfer after which it asks the device again (`TransferProtocol::stalled`).
const STALL_MS: f64 = 3000.0;
/// Upload, readback and both preflights together, for each file sent.
const PREPARATION_MS: f64 = 80_000.0;
/// The slowest a program may go up and be read back, bytes per second: under half the slowest
/// seen over a Z1's network. A transfer that stalls fails sooner, at `STEP_MS` without progress.
const MIN_TRANSFER_RATE: f64 = 8.0 * 1024.0;

/// How long preparing a file of `bytes` may take: `PREPARATION_MS`, and its upload and readback
/// at `MIN_TRANSFER_RATE`.
fn preparation_ms(bytes: u64) -> f64 {
    PREPARATION_MS + ((2.0 * bytes as f64) / MIN_TRANSFER_RATE) * 1000.0
}
const START_MS: f64 = 8_000.0;

/// The tracker the controller and the runner both follow the job with.
pub type SharedTracker = Rc<RefCell<PartedCompletion>>;
/// The transfer in flight, which the controller cancels on Stop.
pub type SharedTransfer = Rc<RefCell<Box<dyn TransferProtocol>>>;

/// What the runner tells the controller, in the order it happens. Each is sent with no borrow
/// of the runner's own state held, so the controller may call back into the tracker or the
/// transfer. The MD5 of a file is the runner's own (the `md-5` crate).
pub enum JobEvent {
    /// Part `part` goes to the machine as `path`.
    Sending { part: u32, path: String },
    /// How far a transfer has come.
    Transfer { stage: TransferStage, transfer: JobTransfer },
    /// The in-flight transfer, so Stop can cancel it synchronously before halting.
    Transferring(Option<SharedTransfer>),
    /// The bed cleaning the machine was set to before the run, which its last part restores.
    BedCleanBefore(Option<bool>),
    /// Part `part` was played from `path`. From here on the controller feeds statuses and
    /// unclaimed lines to the tracker.
    Playing { part: u32, path: String, bed_clean: Option<bool>, tracker: SharedTracker },
}

/// Where the runner sends its events.
pub type JobEvents = Rc<dyn Fn(JobEvent)>;

/// Where part `index` of a run is stored: the run's own file when it is sent whole.
pub fn part_path(adapter: &dyn FirmwareAdapter, id: &str, index: usize, count: usize) -> String {
    if count == 1 { adapter.job().path(id) } else { adapter.job().path(&format!("{id}-{}", index + 1)) }
}

/// The assists a part plays with. The machine cleans the bed after every file it plays, so a
/// part before the last never does; the last cleans as the setup asks, and "device" gives it
/// what the machine was set to before the run.
pub fn part_assists(
    assists: Option<&SetupAssists>,
    bed_clean_before: Option<bool>,
    index: usize,
    count: usize,
) -> Option<SetupAssists> {
    if count == 1 {
        return assists.copied();
    }
    let plate = assists.copied().unwrap_or(SetupAssists::DEVICE);
    if index + 1 < count {
        return Some(SetupAssists { bed_clean: AssistMode::Off, ..plate });
    }
    let Some(before) = bed_clean_before.filter(|_| plate.bed_clean == AssistMode::Device) else {
        return Some(plate);
    };
    Some(SetupAssists { bed_clean: if before { AssistMode::On } else { AssistMode::Off }, ..plate })
}

fn assist_steps(
    context: &OperationContext,
    assists: Option<&SetupAssists>,
    telemetry: &Telemetry,
) -> MachineResult<Vec<AssistStep>> {
    context.adapter.job().assist_plan(assists, telemetry).map_err(refused)
}

/// The key of an assist as a setup names it.
fn assist_name(step: &AssistStep) -> &'static str {
    use openspindle_machine_contract::assists::AssistKey;
    match step.key {
        AssistKey::Vacuum => "vacuum",
        AssistKey::Blow => "blow",
        AssistKey::BedClean => "bedClean",
        AssistKey::AntiStatic => "antiStatic",
    }
}

/// A preparation's context: aborted with the context, or when the preparation outlasts its
/// time. Released on drop.
struct Deadline {
    scoped: OperationContext,
    timer: JoinHandle<()>,
}

impl Drop for Deadline {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

/// Aborts with the context, or when the preparation outlasts `milliseconds`.
fn with_deadline(context: &OperationContext, milliseconds: f64) -> Deadline {
    let preparation = AbortController::new();
    let scoped = OperationContext { signal: preparation.signal(), ..context.clone() };
    let outer = context.signal.clone();
    if outer.aborted() {
        preparation.abort(outer.error());
    }
    let timer = tokio::task::spawn_local(async move {
        let reason = tokio::select! {
            reason = outer.wait() => reason,
            () = sleep_ms(milliseconds) => MachineError::new(
                MachineErrorCode::Timeout,
                "Run preparation timed out. Nothing was retried; check the machine before reconnecting.",
            ),
        };
        preparation.abort(reason);
    });
    Deadline { scoped, timer }
}

/// One immutable upload → readback → play transaction. Data and motion are never
/// retried; any doubt before play leaves the program unstarted. A program sent as parts has
/// every part uploaded and read back before the first plays.
pub async fn prepare_and_start(
    context: &OperationContext,
    request: &RunRequest,
    program: &PreparedProgram,
    events: &JobEvents,
) -> MachineResult<()> {
    let session = &context.session;
    let adapter = context.adapter;
    let job = adapter.job();
    let parts = program.info.parts();
    let deadline = with_deadline(context, parts.iter().map(|part| preparation_ms(part.bytes)).sum());
    let scoped = &deadline.scoped;
    let mut telemetry = preflight(scoped).await?;
    events(JobEvent::BedCleanBefore(job.bed_clean(&telemetry)));
    let assists = part_assists(request.assists.as_ref(), job.bed_clean(&telemetry), 0, parts.len());
    for step in assist_steps(scoped, assists.as_ref(), &telemetry)? {
        let label = format!("the {} assist", assist_name(&step));
        apply_setting(
            scoped,
            step.step,
            &label,
            "The machine did not apply the requested assist mode. Some settings may remain changed; the program was not started.",
        )
        .await?;
    }
    let lines: Vec<&str> = program.text.split('\n').collect();
    for (index, part) in parts.iter().enumerate() {
        let bytes: Arc<[u8]> = part_text(&lines, part).into_bytes().into();
        let path = part_path(adapter, &request.id, index, parts.len());
        events(JobEvent::Sending { part: index as u32, path: path.clone() });
        let md5 = format!("{:x}", Md5::digest(&bytes));
        transfer_program(scoped, job.create_transfer(bytes, &md5, &path), events).await?;
    }
    telemetry = preflight(scoped).await?;
    if !assist_steps(scoped, assists.as_ref(), &telemetry)?.is_empty() {
        return Err(refused("Machine assist settings changed during transfer. Review them before Run."));
    }
    let Some(identity) = session.identity() else {
        return Err(connection_lost("The machine is disconnected."));
    };
    // Kept, the tool the machine holds stays: a first change to it changes nothing.
    let reset =
        if request.keep_tool == Some(true) { None } else { job.tool_reset(program, &identity, &telemetry) };
    if let Some(reset) = reset {
        apply_setting(
            scoped,
            reset,
            "forgetting the tool",
            "The machine did not forget its tool, so the first tool change might not stop; the program was not started.",
        )
        .await?;
    }
    let clock = context.clock.clone();
    let tracker = Rc::new(RefCell::new(PartedCompletion::new(
        program,
        Box::new(move |part, bed_clean| adapter.job().create_completion(part, bed_clean, clock.clone())),
    )));
    play(
        scoped,
        &tracker,
        0,
        part_path(adapter, &request.id, 0, parts.len()),
        job.bed_clean(&telemetry),
        events,
    )
    .await
}

/// Plays part `index`, which the tracker gave to this start (`claim_next`) once the one before
/// it completed. Every part was sent before the first played, so this is the same preflight as
/// before any play, the last part's bed cleaning as the setup asks, and one play.
pub async fn play_next_part(
    context: &OperationContext,
    request: &RunRequest,
    bed_clean_before: Option<bool>,
    tracker: &SharedTracker,
    index: usize,
    events: &JobEvents,
) -> MachineResult<()> {
    let adapter = context.adapter;
    let count = tracker.borrow().parts().len();
    let deadline = with_deadline(context, PREPARATION_MS);
    let scoped = &deadline.scoped;
    let mut telemetry = preflight(scoped).await?;
    let assists = part_assists(request.assists.as_ref(), bed_clean_before, index, count);
    let steps = assist_steps(scoped, assists.as_ref(), &telemetry)?;
    let applied = !steps.is_empty();
    let failure = format!(
        "The machine did not apply the requested assist mode; part {} of {count} was not started.",
        index + 1
    );
    for step in steps {
        let label = format!("the {} assist", assist_name(&step));
        apply_setting(scoped, step.step, &label, &failure).await?;
    }
    if applied {
        telemetry = preflight(scoped).await?;
    }
    play(
        scoped,
        tracker,
        index,
        part_path(adapter, &request.id, index, count),
        adapter.job().bed_clean(&telemetry),
        events,
    )
    .await
}

/// Homed axes (G28.6 and its acknowledgement) plus a fresh status that passes the run rules.
async fn preflight(context: &OperationContext) -> MachineResult<Telemetry> {
    let session = &context.session;
    let adapter = context.adapter;
    let mut homed: Option<bool> = None;
    let report = session.request(
        vec![adapter.job().homed_query()],
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            if let Some(parsed) = adapter.job().homed(&line.text) {
                homed = Some(parsed.homed);
                return if parsed.acknowledged {
                    ReplyVerdict::Done(parsed.homed)
                } else {
                    ReplyVerdict::Consumed
                };
            }
            if line.kind == LineKind::Ack
                && let Some(homed) = homed
            {
                return ReplyVerdict::Done(homed);
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected the homed-axes check: {}",
                    excerpt(&line.text)
                )));
            }
            ReplyVerdict::Ignored
        },
        ReplyOptions::new(
            STEP_MS,
            "Timed out checking the machine state and homed axes. No play command was sent.",
            &context.signal,
        ),
    );
    if !report.await? {
        return Err(refused("Home all reported axes before Run."));
    }
    let telemetry =
        fresh_status(context, "Timed out waiting for fresh machine status. No play command was sent.")
            .await?;
    require_admission(context, AdmissionRequest::Operation(Operation::Run), &telemetry)?;
    Ok(telemetry)
}

/// Sends a setting, then awaits its acknowledgement and a newer status showing it applied.
async fn apply_setting(
    context: &OperationContext,
    step: SettingStep,
    label: &str,
    failure: &str,
) -> MachineResult<()> {
    let session = &context.session;
    let after = session.store.sequence();
    send_acknowledged(context, &step.frame, label).await?;
    session.request_status(true);
    let applied = step.applied;
    session
        .store
        .wait_for(
            move |telemetry| applied(telemetry),
            StatusWait::new(STEP_MS, failure, &context.signal).after(after),
        )
        .await?;
    Ok(())
}

fn send_acknowledged(
    context: &OperationContext,
    frame: &OutboundFrame,
    label: &str,
) -> impl Future<Output = MachineResult<()>> + use<> {
    let timeout_message = format!("The machine did not acknowledge {label}. The program was not started.");
    let label = label.to_owned();
    context.session.request(
        vec![frame.clone()],
        move |event| {
            let Some(line) = event.line() else { return ReplyVerdict::Ignored };
            if line.kind == LineKind::Ack {
                return ReplyVerdict::Done(());
            }
            if line.kind.is_failure() {
                return ReplyVerdict::Fail(rejected(format!(
                    "The machine rejected {label}: {}",
                    excerpt(&line.text)
                )));
            }
            ReplyVerdict::Ignored
        },
        ReplyOptions::new(STEP_MS, timeout_message, &context.signal),
    )
}

/// Asks the device again after each `STALL_MS` of silence in a transfer, until dropped.
struct StallWatch {
    task: JoinHandle<()>,
}

impl Drop for StallWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Upload then full readback. Status polling pauses: the link belongs to the transfer.
async fn transfer_program(
    context: &OperationContext,
    protocol: Box<dyn TransferProtocol>,
    events: &JobEvents,
) -> MachineResult<()> {
    let session = &context.session;
    let protocol: SharedTransfer = Rc::new(RefCell::new(protocol));
    let progress = {
        let protocol = protocol.clone();
        let events = events.clone();
        move || {
            let event = {
                let protocol = protocol.borrow();
                JobEvent::Transfer {
                    stage: protocol.stage(),
                    transfer: JobTransfer {
                        uploaded_bytes: protocol.uploaded_bytes(),
                        verified_bytes: protocol.verified_bytes(),
                        total_bytes: protocol.total_bytes(),
                    },
                }
            };
            events(event);
        }
    };
    progress();
    events(JobEvent::Transferring(Some(protocol.clone())));
    let suspension = session.suspend_polling();
    let stall_deadline = Rc::new(Cell::new(Instant::now() + duration_ms(STALL_MS)));
    let watch = {
        let deadline = stall_deadline.clone();
        let protocol = protocol.clone();
        let session = Rc::downgrade(session);
        StallWatch {
            task: tokio::task::spawn_local(async move {
                loop {
                    tokio::time::sleep_until(deadline.get()).await;
                    // A transfer event may have moved the deadline meanwhile.
                    if Instant::now() < deadline.get() {
                        continue;
                    }
                    let Some(session) = session.upgrade() else { return };
                    let frames = protocol.borrow_mut().stalled();
                    for frame in &frames {
                        let _ = session.send(frame);
                    }
                    deadline.set(Instant::now() + duration_ms(STALL_MS));
                }
            }),
        }
    };
    let frames = protocol.borrow_mut().start();
    let handler = {
        let protocol = protocol.clone();
        let session = Rc::downgrade(session);
        let deadline = stall_deadline.clone();
        move |event: &ReplyEvent| match event {
            ReplyEvent::Line(line) => {
                if line.kind.is_failure() {
                    ReplyVerdict::Fail(rejected(format!(
                        "The machine rejected the file transfer: {}. The program was not started.",
                        excerpt(&line.text)
                    )))
                } else {
                    ReplyVerdict::Ignored
                }
            }
            ReplyEvent::Transfer(frame) => {
                deadline.set(Instant::now() + duration_ms(STALL_MS));
                let received = protocol.borrow_mut().receive(frame);
                let frames = match received {
                    Ok(frames) => frames,
                    Err(error) => {
                        return ReplyVerdict::Fail(rejected(format!(
                            "{} The program was not started.",
                            error.0
                        )));
                    }
                };
                if let Some(session) = session.upgrade() {
                    for frame in &frames {
                        if let Err(error) = session.send(frame) {
                            return ReplyVerdict::Fail(error);
                        }
                    }
                }
                progress();
                // A part sent next must not meet this transfer's last acknowledgement.
                if protocol.borrow().finished() { ReplyVerdict::Done(()) } else { ReplyVerdict::Consumed }
            }
            _ => ReplyVerdict::Ignored,
        }
    };
    let result = session
        .request(
            frames,
            handler,
            ReplyOptions::new(
                STEP_MS,
                "File transfer timed out. The program was not started.",
                &context.signal,
            )
            .rearm(),
        )
        .await;
    if result.is_err() && !session.is_closed() {
        let frames = protocol.borrow_mut().cancel();
        for frame in &frames {
            let _ = session.send(frame);
        }
    }
    drop(watch);
    events(JobEvent::Transferring(None));
    drop(suspension);
    result
}

/// Sends exactly one play; the part starts only when the machine reports player progress.
async fn play(
    context: &OperationContext,
    tracker: &SharedTracker,
    index: usize,
    path: String,
    bed_clean: Option<bool>,
    events: &JobEvents,
) -> MachineResult<()> {
    let session = &context.session;
    let adapter = context.adapter;
    tracker.borrow_mut().begin(index, bed_clean)?;
    events(JobEvent::Playing { part: index as u32, path: path.clone(), bed_clean, tracker: tracker.clone() });
    let starting = AbortController::new();
    let signal = context.signal.any(&starting.signal());
    let unconfirmed = "The machine has not confirmed the program started. Watch the machine; Stop remains available. Run was not retried.";
    let refusal = session.expect(
        |event| match event.line() {
            Some(line) if line.kind.is_failure() => ReplyVerdict::<Infallible>::Fail(rejected(format!(
                "The machine did not start the program: {}",
                excerpt(&line.text)
            ))),
            _ => ReplyVerdict::Ignored,
        },
        ReplyOptions::new(START_MS, unconfirmed, &signal),
    );
    let watched = tracker.clone();
    let started = session.store.wait_for(
        move |_| watched.try_borrow().is_ok_and(|tracker| tracker.update().phase != JobPhase::Starting),
        StatusWait::new(START_MS, unconfirmed, &signal),
    );
    let result: MachineResult<()> = async {
        session.send(&adapter.job().play(&path))?;
        session.request_status(true);
        tokio::select! {
            started = started => started.map(|_| ()),
            refusal = refusal => match refusal {
                Ok(never) => match never {},
                Err(error) => Err(error),
            },
        }
    }
    .await;
    if !starting.signal().aborted() {
        starting.abort(MachineError::new(MachineErrorCode::Cancelled, "The start check ended."));
    }
    match result {
        // The tracker keeps following a start that may still happen; Stop stays available.
        Err(error) if error.is(MachineErrorCode::Timeout) => {
            return Err(MachineError::new(MachineErrorCode::Unverified, unconfirmed));
        }
        Err(error) => return Err(error),
        Ok(()) => {}
    }
    context.signal.check()
}
