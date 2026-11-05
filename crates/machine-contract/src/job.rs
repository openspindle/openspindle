//! A Run and what the machine does with it: the request, the program as the machine
//! will execute it, and the job's state while it is sent, verified, played and finished.

use serde::{Deserialize, Serialize};

use crate::assists::SetupAssists;
use crate::primitives::{is_uuid, validate_display_name};
use crate::telemetry::JobProgress;
use crate::{Invalid, check};

const MIB: usize = 1024 * 1024;

/// The largest program Run accepts, in UTF-8 bytes and source lines.
pub const RUN_PROGRAM_BYTES: usize = 10 * MIB;
pub const RUN_PROGRAM_LINES: usize = 1_000_000;
/// The largest file sent to the machine. A longer program is sent as parts split at its tool
/// changes (`ProgramPart`), all of them before the first plays.
pub const RUN_FILE_BYTES: usize = 4 * MIB;
pub const RUN_FILE_LINES: usize = 250_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRequest {
    /// A fresh UUID per Run; a used id is never replayed.
    pub id: String,
    pub name: String,
    pub source: String,
    pub assists: Option<SetupAssists>,
    /// Keep the tool the machine holds: Run does not make it forget the tool before play, so a
    /// first tool change to that tool changes nothing and the job starts without stopping for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_tool: Option<bool>,
    /// The program's operations whose probing reports contacts (`JobMeasurement::Contacts`), by
    /// id, in program order: the job names each routine's contacts after the next of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<String>,
    /// The program line to start from, past its first: the machine plays the lines from there,
    /// led by what the lines before would have set (`ProgramStart`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u64>,
}

impl RunRequest {
    pub fn validate(&self) -> Result<(), Invalid> {
        check(is_uuid(&self.id), "Expected a run id.")?;
        validate_display_name(&self.name)?;
        check(self.contacts.iter().all(|id| !id.is_empty()), "Expected an operation id.")?;
        check(!self.source.is_empty(), "The NC program is empty.")?;
        check(self.start_line.is_none_or(|line| line > 1), "Expected a line past the first.")?;
        check(
            self.source.len() <= RUN_PROGRAM_BYTES,
            &format!("Run supports NC programs up to {} MiB.", RUN_PROGRAM_BYTES / MIB),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeReason {
    LineNumber,
    Case,
    Pause,
    ToolNumber,
    ToolChangeStop,
    SpindleSpeed,
}

/// A line the dialect changed, as it was and as it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramChange {
    pub line: u64,
    pub before: String,
    pub after: String,
    pub reason: ChangeReason,
}

/// One file of a program sent as several: prepared lines from a tool change up to the next
/// part's, between lines the dialect adds so that the part plays as it would within the whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramPart {
    /// Inclusive 1-based lines of the prepared program.
    pub start_line: u64,
    pub end_line: u64,
    /// Restores the modal state the program had reached at the cut.
    pub before: Vec<String>,
    /// Ends the part with the machine idle, as the next one expects.
    pub after: Vec<String>,
    /// The part's file, in bytes.
    pub bytes: u64,
}

/// Where a program starts when it does not start at its first line: its first part begins there,
/// and that part's `before` lines lead the machine to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramStart {
    /// The 1-based line of the prepared program.
    pub line: u64,
    /// The tool the file changes to before it starts the spindle, as the program's first tool
    /// change does from its first line.
    pub tool: Option<i32>,
}

/// What the machine will actually execute after dialect normalization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedProgram {
    pub text: String,
    #[serde(flatten)]
    pub info: ProgramInfo,
}

/// The prepared program without its text, as carried in job state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramInfo {
    pub line_count: u64,
    pub bytes: u64,
    /// 1-based lines holding the dialect's program pause.
    pub pause_lines: Vec<u64>,
    pub changes: Vec<ProgramChange>,
    /// Total changes; `changes` is capped.
    pub change_count: u64,
    /// The files the program is sent as, in order: one with every line, or parts when it
    /// exceeds a file's limits. None from a sender before parts, which sent every line as one.
    #[serde(default)]
    pub parts: Vec<ProgramPart>,
    /// Where it starts, when not at its first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<ProgramStart>,
}

impl ProgramInfo {
    /// The files the program is sent as.
    pub fn parts(&self) -> Vec<ProgramPart> {
        if !self.parts.is_empty() {
            return self.parts.clone();
        }
        vec![ProgramPart {
            start_line: 1,
            end_line: self.line_count,
            before: vec![],
            after: vec![],
            bytes: self.bytes,
        }]
    }
}

/// A part's file, from the prepared program's lines (its text split at line feeds).
pub fn part_text(lines: &[&str], part: &ProgramPart) -> String {
    let start = (part.start_line as usize).saturating_sub(1).min(lines.len());
    let end = (part.end_line as usize).min(lines.len()).max(start);
    let mut text = String::new();
    for line in part
        .before
        .iter()
        .map(String::as_str)
        .chain(lines[start..end].iter().copied())
        .chain(part.after.iter().map(String::as_str))
    {
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// The lines of a part's file.
pub fn part_line_count(part: &ProgramPart) -> u64 {
    part.before.len() as u64 + part.end_line + 1 - part.start_line + part.after.len() as u64
}

/// The program line a line of a part's file plays. Lines the dialect adds belong to the part's
/// ends: before its first line nothing of the part has played.
pub fn program_line_of(part: &ProgramPart, file_line: u64) -> u64 {
    let index = file_line as i64 - part.before.len() as i64;
    if index < 1 {
        return part.start_line - 1;
    }
    part.end_line.min(part.start_line + index as u64 - 1)
}

/// The line of a part's file that plays a program line of the part.
pub fn file_line_of(part: &ProgramPart, program_line: u64) -> u64 {
    part.before.len() as u64 + program_line + 1 - part.start_line
}

/// The firmware's result for a program: prepared, or why not (and where).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PrepareResult {
    Prepared { ok: True, program: PreparedProgram },
    Refused { ok: False, error: String, line: Option<u64> },
}

/// The literal `true` of a discriminated union.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
pub struct True;
/// The literal `false` of a discriminated union.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
pub struct False;

impl TryFrom<bool> for True {
    type Error = &'static str;
    fn try_from(value: bool) -> Result<Self, Self::Error> {
        if value { Ok(Self) } else { Err("expected true") }
    }
}
impl From<True> for bool {
    fn from(_: True) -> Self {
        true
    }
}
impl TryFrom<bool> for False {
    type Error = &'static str;
    fn try_from(value: bool) -> Result<Self, Self::Error> {
        if value { Err("expected false") } else { Ok(Self) }
    }
}
impl From<False> for bool {
    fn from(_: False) -> Self {
        false
    }
}

impl PrepareResult {
    pub fn prepared(program: PreparedProgram) -> Self {
        Self::Prepared { ok: True, program }
    }

    pub fn refused(error: impl Into<String>, line: Option<u64>) -> Self {
        Self::Refused { ok: False, error: error.into(), line }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobPhase {
    Preparing,
    Uploading,
    Verifying,
    Starting,
    Running,
    Paused,
    Finishing,
    Cleaning,
    /// The connection dropped under a program the machine was playing: it plays on, and the
    /// controller connects again to follow it.
    Reconnecting,
    Completed,
    Stopped,
    Failed,
    Unverified,
    Lost,
}

impl JobPhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Stopped | Self::Failed | Self::Unverified | Self::Lost)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Uploading => "uploading",
            Self::Verifying => "verifying",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Finishing => "finishing",
            Self::Cleaning => "cleaning",
            Self::Reconnecting => "reconnecting",
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Unverified => "unverified",
            Self::Lost => "lost",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WaitReason {
    ToolChange,
    ProgramPause,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobWait {
    pub reason: WaitReason,
    /// The 1-based program line the player stopped at, when reported.
    pub line: Option<u64>,
    pub requested_tool: Option<i64>,
    pub since: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobFault {
    pub at: f64,
    pub line: Option<u64>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TouchTarget {
    Surface,
    ToolSensor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GridStatus {
    Probing,
    Completed,
    Failed,
}

/// The most contacts one 3D probing routine may report, with room to spare: it makes at most
/// 10, two on a top and two on each of two sides on each of two axes.
pub const MAX_ROUTINE_CONTACTS: usize = 16;

/// What the machine measured during the job, in the order it reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum JobMeasurement {
    /// A probe contact, in machine coordinates.
    Touch {
        /// The stock (the machine's Z probe) or its tool sensor measuring the tool changed to.
        target: TouchTarget,
        /// The tool a tool-sensor touch measured, when reported.
        tool: Option<i64>,
        machine: [f64; 3],
        /// Its work X and Y, from the work origin the machine reported with it.
        #[serde(default)]
        work: Option<[f64; 2]>,
        /// The program line the machine reported while measuring.
        line: Option<u64>,
        at: f64,
    },
    /// A rectangular grid the machine probed: filled in point by point as it reports them, then
    /// replaced by the height map it prints. Heights are relative to the first point, rows from
    /// the grid's far edge down as the machine prints them.
    Grid {
        /// Machine X and Y of the first point.
        start: [f64; 2],
        width: f64,
        depth: f64,
        columns: u32,
        rows: u32,
        heights: Vec<Vec<Option<f64>>>,
        /// Millimetre offsets from the first point, in the order of `heights`.
        x_coordinates: Vec<f64>,
        y_coordinates: Vec<f64>,
        /// The spread between the highest and lowest point, as the machine reported it.
        range: Option<f64>,
        status: GridStatus,
        line: Option<u64>,
        at: f64,
    },
    /// The contacts one of the machine's 3D probing routines reported, in machine coordinates
    /// and in the order it made them, and the operation of the run's program that made them
    /// (`RunRequest::contacts`); None where the program has no operation left to name them after.
    Contacts {
        contacts: Vec<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<String>,
        line: Option<u64>,
        at: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobTransfer {
    pub uploaded_bytes: u64,
    pub verified_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    pub id: String,
    pub name: String,
    pub path: String,
    pub phase: JobPhase,
    pub program: ProgramInfo,
    /// The part being sent or played, an index into the program's parts.
    #[serde(default)]
    pub part: u32,
    pub transfer: JobTransfer,
    pub progress: Option<JobProgress>,
    /// The line after the last program pause the job resumed from, where the machine plays on.
    /// The reported line moves only with feed moves, so after a pause it can stay on the line
    /// before it while probing, rapids and tool changes run. None before any resume.
    #[serde(default)]
    pub resumed_line: Option<u64>,
    pub wait: Option<JobWait>,
    pub faults: Vec<JobFault>,
    /// What the machine measured, in the order it reported it: only its own routines report.
    #[serde(default)]
    pub measurements: Vec<JobMeasurement>,
    /// Finishing or cleaning is taking longer than expected; the job is still tracked.
    pub overdue: bool,
    /// Bed cleaning after the program, as observed before play.
    pub bed_clean: Option<bool>,
    pub error: Option<String>,
    pub started_at: f64,
    pub ended_at: Option<f64>,
}

impl JobState {
    pub fn is_active(&self) -> bool {
        !self.phase.is_terminal()
    }
}

pub fn is_job_active(job: Option<&JobState>) -> bool {
    job.is_some_and(JobState::is_active)
}
