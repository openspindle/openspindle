//! When a program the Z1 plays has finished, from its status and the lines it
//! reports.

use std::collections::HashSet;

use openspindle_machine_contract::job::{JobFault, JobPhase, JobWait, PreparedProgram, WaitReason};
use openspindle_machine_contract::telemetry::{JobProgress, MachineState, Telemetry};

use super::measurements::MakeraMeasurements;
use crate::firmware::adapter::{Clock, CompletionTracker, CompletionUpdate, Line, LineKind};

const MAX_FAULTS: usize = 50;
/// The firmware keeps its done snapshot for one second, then drops P.
const FINISHING_OVERDUE_MS: f64 = 30_000.0;
const CLEANING_OVERDUE_MS: f64 = 180_000.0;
/// A play the machine never reports as running is abandoned after this long.
const START_LIMIT_MS: f64 = 30_000.0;

fn idle_and_stopped(telemetry: &Telemetry) -> bool {
    telemetry.state == MachineState::Idle
        && telemetry.spindle_on != Some(true)
        && telemetry.spindle_rpm.unwrap_or(0.0) == 0.0
}

/// Player.cpp lifecycle: while playing, status carries P:line,percent,elapsed with a rounded
/// percentage. After the last block the player reports a done snapshot (percent 100, line =
/// requested lines) for about a second, then P disappears. An abort reports its own snapshot
/// for three polls. So a job is complete only when P disappears after the done snapshot,
/// with the machine idle and no abort or halt evidence; bed cleaning then runs after it.
pub struct MakeraCompletion {
    /// The phase, progress, wait, faults, measurements and error as last reported.
    update: CompletionUpdate,
    measured: MakeraMeasurements,
    stream_seen: bool,
    done_seen: bool,
    /// The connection dropped and no status has shown the program playing since.
    reconnecting: bool,
    cleaning_done: bool,
    abort_evidence: Option<String>,
    stop_requested_at: Option<f64>,
    pause_requested_at: Option<f64>,
    finishing_since: Option<f64>,
    pause_lines: HashSet<u64>,
    bed_clean: Option<bool>,
    clock: Clock,
    created_at: f64,
}

impl MakeraCompletion {
    pub fn new(program: &PreparedProgram, bed_clean: Option<bool>, now: Clock) -> Self {
        let created_at = now();
        Self {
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
            measured: MakeraMeasurements::new(),
            stream_seen: false,
            done_seen: false,
            reconnecting: false,
            cleaning_done: false,
            abort_evidence: None,
            stop_requested_at: None,
            pause_requested_at: None,
            finishing_since: None,
            pause_lines: program.info.pause_lines.iter().copied().collect(),
            bed_clean,
            clock: now,
            created_at,
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    fn playing(&mut self, telemetry: &Telemetry, progress: JobProgress) {
        self.stream_seen = true;
        self.update.progress = Some(progress);
        // The done snapshot lasts a second once the rounded percentage reaches 100: the player
        // has read the whole file. Its line moves only with feed moves, so a program ending in
        // rapids, spindle off and a park reports 100 % on its last feed move's line, short of the
        // program's line count; the machine runs those last lines after it.
        self.update.near_end = progress.percent >= 99.0;
        if progress.percent == 100.0 {
            self.done_seen = true;
        }
        match telemetry.state {
            MachineState::Tool => self.pause(WaitReason::ToolChange, progress.line, telemetry.requested_tool),
            MachineState::Pause => self.pause(self.pause_reason(progress.line), progress.line, None),
            MachineState::Hold => self.pause(WaitReason::Hold, progress.line, None),
            // Suspending: the queue drains before the machine reports Pause.
            MachineState::Wait if self.update.phase != JobPhase::Reconnecting => {}
            _ => {
                let resumed = self
                    .update
                    .wait
                    .as_ref()
                    .filter(|wait| wait.reason == WaitReason::ProgramPause)
                    .map(|wait| self.pause_line(wait.line) + 1);
                if resumed.is_some() {
                    self.update.resumed_line = resumed;
                }
                self.update.wait = None;
                self.pause_requested_at = None;
                self.update.phase = if self.done_seen { JobPhase::Finishing } else { JobPhase::Running };
            }
        }
    }

    fn pause_reason(&self, line: u64) -> WaitReason {
        if self.pause_requested_at.is_some() {
            return WaitReason::Hold;
        }
        // Suspended by an M600, the player reports the line before it: suspend_command saves
        // the lines played so far, and the M600 counts once it returns.
        if self.pause_lines.contains(&line) || self.pause_lines.contains(&(line + 1)) {
            return WaitReason::ProgramPause;
        }
        WaitReason::Hold
    }

    /// The program pause a wait reported at `line` is at: the line after it, else the line.
    fn pause_line(&self, line: Option<u64>) -> u64 {
        let Some(line) = line else { return 0 };
        if self.pause_lines.contains(&(line + 1)) { line + 1 } else { line }
    }

    fn pause(&mut self, reason: WaitReason, line: u64, requested_tool: Option<f64>) {
        self.update.phase = JobPhase::Paused;
        if self.update.wait.as_ref().is_some_and(|wait| wait.reason == reason && wait.line == Some(line)) {
            return;
        }
        self.update.wait = Some(JobWait {
            reason,
            line: Some(line),
            requested_tool: requested_tool.map(|tool| tool as i64),
            since: self.now(),
        });
    }

    /// P disappeared after the stream had started.
    fn stopped(&mut self, telemetry: &Telemetry) {
        self.update.wait = None;
        if self.abort_evidence.is_some() || !self.done_seen {
            if self.abort_evidence.is_some() {
                self.settle_aborted();
            } else if self.reconnecting {
                self.finish(
                    JobPhase::Unverified,
                    Some("The program ended while the connection was lost. Check the machine.".into()),
                );
            } else {
                self.finish(
                    JobPhase::Unverified,
                    Some(
                        "Program progress disappeared without the machine's completion report. Check the machine."
                            .into(),
                    ),
                );
            }
            return;
        }
        let cleaning = telemetry.bed_clean_auto.or(self.bed_clean) == Some(true);
        if cleaning && !self.cleaning_done {
            self.update.phase = JobPhase::Cleaning;
            return;
        }
        if !idle_and_stopped(telemetry) {
            self.update.phase = if cleaning { JobPhase::Cleaning } else { JobPhase::Finishing };
            return;
        }
        let error = self.update.faults.first().map(|first| {
            let count = self.update.faults.len();
            let errors = if count == 1 { "an error".to_owned() } else { format!("{count} errors") };
            format!("The machine reported {errors} during the program: {}", first.message)
        });
        match error {
            Some(error) => self.finish(JobPhase::Failed, Some(error)),
            None => self.finish(JobPhase::Completed, None),
        }
    }

    /// The machine's own report (an alarm or error line) explains an abort best.
    fn settle_aborted(&mut self) {
        if self.stop_requested_at.is_some() {
            self.finish(JobPhase::Stopped, None);
            return;
        }
        let detail = self
            .update
            .faults
            .first()
            .map(|fault| fault.message.as_str())
            .or(self.abort_evidence.as_deref())
            .unwrap_or("The program was aborted.");
        let error = format!("The machine aborted the program: {detail}");
        self.finish(JobPhase::Failed, Some(error));
    }

    fn finish(&mut self, phase: JobPhase, error: Option<String>) {
        self.update.phase = phase;
        self.update.wait = None;
        self.update.overdue = false;
        self.update.error = error;
    }
}

impl CompletionTracker for MakeraCompletion {
    fn update(&self) -> &CompletionUpdate {
        &self.update
    }

    fn status(&mut self, telemetry: &Telemetry) -> &CompletionUpdate {
        if self.update.phase.is_terminal() {
            return &self.update;
        }
        if matches!(telemetry.state, MachineState::Alarm | MachineState::Sleep) {
            let state = telemetry.state.name();
            self.abort_evidence.get_or_insert_with(|| match telemetry.alarm {
                None => format!("The machine entered {state}"),
                Some(alarm) => format!("The machine entered {state} (halt reason {alarm})"),
            });
            self.settle_aborted();
            return &self.update;
        }
        if let Some(job) = telemetry.job {
            self.playing(telemetry, job);
        } else if self.stream_seen {
            self.stopped(telemetry);
        }
        self.reconnecting = false;
        &self.update
    }

    fn line(&mut self, line: &Line, telemetry: Option<&Telemetry>) -> &CompletionUpdate {
        if self.update.phase.is_terminal() {
            return &self.update;
        }
        let now = self.now();
        if self.measured.read(&line.text, telemetry, now) {
            self.update.measurements.clear();
            self.update.measurements.extend_from_slice(self.measured.list());
        }
        match line.kind {
            LineKind::Halt | LineKind::Abort => {
                self.abort_evidence.get_or_insert_with(|| line.text.clone());
            }
            LineKind::AutomationDone => {
                // Tool changes print the same line; only the one after the done snapshot ends cleaning.
                if self.done_seen {
                    self.cleaning_done = true;
                }
            }
            LineKind::Error | LineKind::Alarm | LineKind::JobFault => {
                if self.update.faults.len() < MAX_FAULTS {
                    let at = self.now();
                    let played = telemetry
                        .and_then(|telemetry| telemetry.job)
                        .or(self.update.progress)
                        .map(|progress| progress.line);
                    self.update.faults.push(JobFault { at, line: played, message: line.text.clone() });
                }
            }
            LineKind::Ack | LineKind::Rejection | LineKind::Info => {}
        }
        &self.update
    }

    fn pause_requested(&mut self) {
        self.pause_requested_at = Some(self.now());
    }

    fn stop_requested(&mut self) {
        self.stop_requested_at = Some(self.now());
    }

    fn disconnected(&mut self) -> &CompletionUpdate {
        if !self.stream_seen {
            return self.abandoned();
        }
        if !self.update.phase.is_terminal() {
            self.reconnecting = true;
            self.update.phase = JobPhase::Reconnecting;
            self.update.wait = None;
        }
        &self.update
    }

    fn abandoned(&mut self) -> &CompletionUpdate {
        if !self.update.phase.is_terminal() {
            self.update.phase = JobPhase::Lost;
            self.update.wait = None;
            self.update.error = Some(
                "Connection lost. The job may still be running on the machine; check it before reconnecting."
                    .into(),
            );
        }
        &self.update
    }

    fn tick(&mut self, now: f64) -> &CompletionUpdate {
        if self.update.phase == JobPhase::Starting && now - self.created_at > START_LIMIT_MS {
            self.finish(
                JobPhase::Unverified,
                Some(
                    "The machine never reported the program running. Check the machine before running again."
                        .into(),
                ),
            );
        }
        if matches!(self.update.phase, JobPhase::Finishing | JobPhase::Cleaning) {
            let since = *self.finishing_since.get_or_insert(now);
            let limit = if self.update.phase == JobPhase::Cleaning {
                CLEANING_OVERDUE_MS
            } else {
                FINISHING_OVERDUE_MS
            };
            self.update.overdue = now - since > limit;
        }
        &self.update
    }

    /// A program stream exists: acknowledgements belong to played lines.
    fn streaming(&self) -> bool {
        !self.update.phase.is_terminal()
    }
}
