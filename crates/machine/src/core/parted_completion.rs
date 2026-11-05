//! A program followed as one job while its parts play one after another

use openspindle_machine_contract::job::{
    JobFault, JobMeasurement, JobPhase, JobWait, PreparedProgram, ProgramInfo, ProgramPart, file_line_of,
    part_line_count, program_line_of,
};
use openspindle_machine_contract::telemetry::{JobProgress, MachineState, Telemetry};

use crate::firmware::adapter::{CompletionTracker, CompletionUpdate, Line};

use super::errors::{MachineError, MachineErrorCode, MachineResult};

/// The firmware's tracker for one part's file.
pub type PartTracker = Box<dyn Fn(&PreparedProgram, Option<bool>) -> Box<dyn CompletionTracker> + Send>;

/// As many as a job reports (`JobStateSchema`).
const MAX_MEASUREMENTS: usize = 100;

/// A part's file as a program of its own: the firmware's tracker counts its lines. Only the
/// program's pause lines are read.
pub fn part_program(program: &PreparedProgram, part: &ProgramPart) -> PreparedProgram {
    part_program_of(&program.info.pause_lines, part)
}

fn part_program_of(pause_lines: &[u64], part: &ProgramPart) -> PreparedProgram {
    PreparedProgram {
        text: String::new(),
        info: ProgramInfo {
            line_count: part_line_count(part),
            bytes: part.bytes,
            pause_lines: pause_lines
                .iter()
                .filter(|&&line| line >= part.start_line && line <= part.end_line)
                .map(|&line| file_line_of(part, line))
                .collect(),
            changes: vec![],
            change_count: 0,
            parts: vec![],
            start: None,
        },
    }
}

/// A line of the part's file as the program's line; unchanged without a part.
fn map_line(part: Option<&ProgramPart>, line: Option<u64>) -> Option<u64> {
    line.map(|line| part.map_or(line, |part| program_line_of(part, line)))
}

fn map_fault(part: Option<&ProgramPart>, fault: &JobFault) -> JobFault {
    JobFault { line: map_line(part, fault.line), ..fault.clone() }
}

fn map_measurement(part: Option<&ProgramPart>, measurement: &JobMeasurement) -> JobMeasurement {
    let mut mapped = measurement.clone();
    match &mut mapped {
        JobMeasurement::Touch { line, .. }
        | JobMeasurement::Grid { line, .. }
        | JobMeasurement::Contacts { line, .. } => {
            *line = map_line(part, *line);
        }
    }
    mapped
}

/// How the job ended between parts.
#[derive(Debug, Clone)]
struct Ended {
    phase: JobPhase,
    error: Option<String>,
}

/// A program followed as one job while its parts play one after another, each followed by the
/// firmware's own tracker. Lines are the program's, progress and elapsed time run over every
/// part, and faults and measurements accumulate. When a part before the last completes, the
/// job is starting the next one until `begin` follows it: `claim_next` gives that part to one
/// start, and a part that did not start is never started again.
///
/// The update is kept as of the last call that changed it: `update` lends it, and the calls that
/// report it (`status`, `line`, `tick`, `disconnected`) return a copy, which outlives the
/// tracker's borrow.
pub struct PartedCompletion {
    parts: Vec<ProgramPart>,
    /// The program's pause lines, all a part's program needs of it.
    pause_lines: Vec<u64>,
    create: PartTracker,
    total_bytes: u64,
    index: usize,
    current: Option<Box<dyn CompletionTracker>>,
    /// What the parts before the current one reported, in program lines.
    faults: Vec<JobFault>,
    measurements: Vec<JobMeasurement>,
    elapsed_seconds: f64,
    played_bytes: u64,
    /// Where the previous part ended, until the one playing reports progress.
    carried: Option<JobProgress>,
    /// The line after the last pause a part before resumed from, in program lines.
    carried_resume: Option<u64>,
    /// How the job ended between parts, where no part's tracker follows the machine.
    ended: Option<Ended>,
    /// The next part went to a start; until it begins, no other start gets it.
    claimed: bool,
    update: CompletionUpdate,
}

impl PartedCompletion {
    pub fn new(program: &PreparedProgram, create: PartTracker) -> Self {
        let parts = program.info.parts();
        let total_bytes = parts.iter().map(|part| part.bytes).sum();
        let mut tracker = Self {
            parts,
            pause_lines: program.info.pause_lines.clone(),
            create,
            total_bytes,
            index: 0,
            current: None,
            faults: vec![],
            measurements: vec![],
            elapsed_seconds: 0.0,
            played_bytes: 0,
            carried: None,
            carried_resume: None,
            ended: None,
            claimed: false,
            update: CompletionUpdate {
                phase: JobPhase::Starting,
                progress: None,
                resumed_line: None,
                wait: None,
                faults: vec![],
                measurements: vec![],
                overdue: false,
                error: None,
                near_end: false,
            },
        };
        tracker.refresh();
        tracker
    }

    pub fn parts(&self) -> &[ProgramPart] {
        &self.parts
    }

    /// The part followed: the one playing, or the one that just completed.
    pub fn part(&self) -> u32 {
        self.index as u32
    }

    fn followed(&self) -> Option<&ProgramPart> {
        self.parts.get(self.index)
    }

    /// A part before the last completed and the next has not begun: nothing plays.
    fn between(&self) -> bool {
        self.ended.is_none()
            && self.current.as_ref().is_some_and(|current| current.update().phase == JobPhase::Completed)
            && self.index + 1 < self.parts.len()
    }

    /// Between parts, with no start of the next part yet.
    pub fn awaiting_next(&self) -> bool {
        self.between() && !self.claimed
    }

    /// The next part's index for one start, or None when no part waits for one.
    pub fn claim_next(&mut self) -> Option<usize> {
        if !self.awaiting_next() {
            return None;
        }
        self.claimed = true;
        Some(self.index + 1)
    }

    /// The claimed part did not start: the job ends here, unless Stop or a lost connection ended
    /// it first. A failure after `begin` is the part's own tracker's.
    pub fn failed_to_start(&mut self, error: String) {
        if self.between() {
            self.ended = Some(Ended { phase: JobPhase::Failed, error: Some(error) });
        }
        self.refresh();
    }

    /// Follows part `index` from its play, with the bed cleaning observed before it. Fails for
    /// a part the program does not have, following nothing new.
    pub fn begin(&mut self, index: usize, bed_clean: Option<bool>) -> MachineResult<()> {
        let Some(next) = self.parts.get(index) else {
            return Err(MachineError::new(
                MachineErrorCode::Invalid,
                format!("The program has no part {} of {}.", index + 1, self.parts.len()),
            ));
        };
        let program = part_program_of(&self.pause_lines, next);
        self.claimed = false;
        if let Some(previous) = self.current.take() {
            let update = previous.update();
            let part = self.followed().cloned();
            let part = part.as_ref();
            self.carried = self.progress(update.progress.as_ref()).or(self.carried);
            self.carried_resume = map_line(part, update.resumed_line).or(self.carried_resume);
            self.faults.extend(update.faults.iter().map(|fault| map_fault(part, fault)));
            self.measurements
                .extend(update.measurements.iter().map(|measurement| map_measurement(part, measurement)));
            self.elapsed_seconds += update.progress.as_ref().map_or(0.0, |progress| progress.elapsed_seconds);
            self.played_bytes += part.map_or(0, |part| part.bytes);
        }
        self.index = index;
        self.current = Some((self.create)(&program, bed_clean));
        self.refresh();
        Ok(())
    }

    /// The part's reported progress over the whole program.
    fn progress(&self, reported: Option<&JobProgress>) -> Option<JobProgress> {
        let reported = reported?;
        let part = self.followed()?;
        Some(JobProgress {
            line: program_line_of(part, reported.line),
            percent: 100f64.min(
                (100.0 * (self.played_bytes as f64 + (part.bytes as f64 * reported.percent) / 100.0))
                    / self.total_bytes as f64,
            ),
            elapsed_seconds: self.elapsed_seconds + reported.elapsed_seconds,
        })
    }

    fn compute(&self) -> CompletionUpdate {
        let part = self.followed();
        let inner = self.current.as_ref().map(|current| current.update());
        let last = self.index + 1 == self.parts.len();
        let mut phase = inner.map_or(JobPhase::Starting, |inner| inner.phase);
        // Between parts the job is not finishing: the next part is about to start.
        if !last && matches!(phase, JobPhase::Finishing | JobPhase::Cleaning) {
            phase = JobPhase::Running;
        }
        if !last && phase == JobPhase::Completed {
            phase = JobPhase::Starting;
        }
        if let Some(ended) = &self.ended {
            phase = ended.phase;
        }
        CompletionUpdate {
            phase,
            progress: self.progress(inner.and_then(|inner| inner.progress.as_ref())).or(self.carried),
            resumed_line: map_line(part, inner.and_then(|inner| inner.resumed_line)).or(self.carried_resume),
            wait: inner
                .and_then(|inner| inner.wait.as_ref())
                .map(|wait| JobWait { line: map_line(part, wait.line), ..wait.clone() }),
            faults: self
                .faults
                .iter()
                .cloned()
                .chain(
                    inner
                        .into_iter()
                        .flat_map(|inner| inner.faults.iter().map(|fault| map_fault(part, fault))),
                )
                .collect(),
            measurements: self
                .measurements
                .iter()
                .cloned()
                .chain(inner.into_iter().flat_map(|inner| {
                    inner.measurements.iter().map(|measurement| map_measurement(part, measurement))
                }))
                .take(MAX_MEASUREMENTS)
                .collect(),
            overdue: inner.is_some_and(|inner| inner.overdue),
            error: self
                .ended
                .as_ref()
                .and_then(|ended| ended.error.clone())
                .or_else(|| inner.and_then(|inner| inner.error.clone())),
            near_end: inner.is_some_and(|inner| inner.near_end),
        }
    }

    fn refresh(&mut self) {
        self.update = self.compute();
    }

    pub fn update(&self) -> &CompletionUpdate {
        &self.update
    }

    pub fn status(&mut self, telemetry: &Telemetry) -> CompletionUpdate {
        if self.between() {
            // Nothing plays between parts: an alarm there ends the job.
            let state = match telemetry.state {
                MachineState::Alarm => Some("Alarm"),
                MachineState::Sleep => Some("Sleep"),
                _ => None,
            };
            if let Some(state) = state {
                self.ended = Some(Ended {
                    phase: JobPhase::Failed,
                    error: Some(format!(
                        "The machine entered {state} before part {} of {} started.",
                        self.index + 2,
                        self.parts.len()
                    )),
                });
            }
        } else if let Some(current) = &mut self.current {
            current.status(telemetry);
        }
        self.refresh();
        self.update.clone()
    }

    pub fn line(&mut self, line: &Line, telemetry: Option<&Telemetry>) -> CompletionUpdate {
        if !self.between()
            && let Some(current) = &mut self.current
        {
            current.line(line, telemetry);
        }
        self.refresh();
        self.update.clone()
    }

    pub fn pause_requested(&mut self) {
        if let Some(current) = &mut self.current {
            current.pause_requested();
        }
        self.refresh();
    }

    /// Between parts nothing plays, so Stop ends the job there and then: no part follows.
    pub fn stop_requested(&mut self) {
        if self.between() {
            self.ended = Some(Ended { phase: JobPhase::Stopped, error: None });
        } else if let Some(current) = &mut self.current {
            current.stop_requested();
        }
        self.refresh();
    }

    pub fn disconnected(&mut self) -> CompletionUpdate {
        if self.between() {
            self.ended = Some(Ended {
                phase: JobPhase::Lost,
                error: Some(format!(
                    "Connection lost before part {} of {} started. Check the machine before reconnecting.",
                    self.index + 2,
                    self.parts.len()
                )),
            });
        } else if let Some(current) = &mut self.current {
            current.disconnected();
        }
        self.refresh();
        self.update.clone()
    }

    /// Nothing will follow the program any more: the job ends as lost.
    pub fn abandoned(&mut self) -> CompletionUpdate {
        if let Some(current) = &mut self.current {
            current.abandoned();
        }
        self.refresh();
        self.update.clone()
    }

    pub fn tick(&mut self, now: f64) -> CompletionUpdate {
        if !self.between()
            && let Some(current) = &mut self.current
        {
            current.tick(now);
        }
        self.refresh();
        self.update.clone()
    }

    /// Not between parts: the next part's preflight runs as before any play.
    pub fn streaming(&self) -> bool {
        !self.update.phase.is_terminal() && !self.between()
    }
}
