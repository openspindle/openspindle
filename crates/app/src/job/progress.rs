//! Where a job is: the run as stages (its transfer, each operation, its finish), from the job the
//! machine reports and the setup as Run sent it (or the selected setup before Run), with what the
//! machine measured in each operation. Present makes the Job page's cards of it.

use std::collections::HashSet;

use openspindle_ports::{
    JobMeasurement, JobPhase, JobState, JobWait, OperationKind, OperationOutline, PausePoint, PauseReason,
    ProbingTask, SectionKind, SetupOutline, SetupToolOutline, Tool, ToolpathData, TouchTarget, WaitReason,
};

use crate::AppState;

/// The line a job reports it plays.
pub fn reported_line(job: &JobState) -> Option<u32> {
    job.progress.map(|progress| program_line(progress.line))
}

/// A line the machine reports, as the plan numbers its lines.
pub fn program_line(line: u64) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

/// Where a job is before it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferStep {
    Preparing,
    Uploading,
    Verifying,
    Starting,
}

/// One situation the Job page presents; every one but `Idle` mirrors the machine's job phase.
#[derive(Clone, Copy, Debug)]
pub enum JobKind<'a> {
    Idle,
    Transferring(TransferStep),
    Running,
    WaitingTool(&'a JobWait),
    WaitingReview(&'a JobWait, PausePoint),
    PausedBeforeOperation(PausePoint),
    /// The NC's own pause; the compiled point that explains it, when one does.
    PausedProgram(&'a JobWait, Option<PausePoint>),
    Held,
    Finishing {
        cleaning: bool,
    },
    Ended(JobPhase),
}

impl JobKind<'_> {
    /// The job is inside its program: an operation is running or waits.
    pub fn in_operation(&self) -> bool {
        !matches!(self, Self::Idle | Self::Transferring(_) | Self::Finishing { .. } | Self::Ended(_))
    }
}

/// The setup the stages are about: the run's own as Run sent it, or the selected setup while no
/// job is shown.
pub struct Subject<'a> {
    pub setup: &'a SetupOutline,
    /// Its plan; None while the selected setup's is not ready.
    pub data: Option<&'a ToolpathData>,
    /// The library tools its tool table names.
    pub tools: &'a [Tool],
}

impl<'a> Subject<'a> {
    /// The operation's index in the plan's operations.
    fn span_index(&self, operation: &OperationOutline) -> Option<usize> {
        self.data?.operations.iter().position(|span| span.id == operation.id)
    }

    /// The T numbers the operation's program changes to.
    pub fn changes_to(&self, operation: &OperationOutline) -> Vec<i64> {
        match (self.data, self.span_index(operation)) {
            (Some(data), Some(index)) => data
                .sections
                .iter()
                .filter(|section| {
                    section.kind == SectionKind::ToolChange && usize::from(section.operation) == index
                })
                .filter_map(|section| section.tool)
                .collect(),
            _ => operation.tools.iter().filter_map(|binding| binding.setup).collect(),
        }
    }

    /// The probing task of an operation.
    pub fn task(&self, operation: &OperationOutline) -> Option<ProbingTask> {
        match operation.kind {
            OperationKind::Probing => operation.task,
            _ => None,
        }
    }

    /// An operation's name on its card: an imported operation is named after its toolpath, as its
    /// program names it; any other by its own name.
    pub fn title(&self, operation: &OperationOutline) -> String {
        let imported = operation.file_name.is_some() || operation.fusion.is_some();
        let toolpath =
            self.data.zip(self.span_index(operation)).filter(|_| imported).and_then(|(data, index)| {
                data.sections
                    .iter()
                    .find(|section| {
                        section.kind == SectionKind::Toolpath && usize::from(section.operation) == index
                    })
                    .map(|section| section.name.clone())
            });
        toolpath.unwrap_or_else(|| operation.name.clone())
    }

    /// The section a program line belongs to.
    pub fn section(&self, line: u32) -> Option<&str> {
        let data = self.data?;
        let mut section = None;
        for item in data.sections.iter() {
            if item.first_line > line {
                break;
            }
            if item.last_line >= line {
                section = Some(item.name.as_str());
            }
        }
        section
    }

    /// The setup's tool table entry for T`number`, and the library tool it holds.
    pub fn tool(&self, number: i64) -> (Option<&'a SetupToolOutline>, Option<&'a Tool>) {
        let entry = self.setup.tools.iter().find(|entry| entry.number == Some(number));
        let tool = entry
            .and_then(|entry| entry.tool.as_deref())
            .and_then(|id| self.tools.iter().find(|tool| tool.id == id));
        (entry, tool)
    }
}

/// Where one stage of a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Active,
    Waiting,
    Done,
    Failed,
    Stopped,
    Skipped,
}

/// One operation as the job runs it, with what the machine measured in it.
pub struct OperationStage<'a> {
    pub operation: &'a OperationOutline,
    pub status: Status,
    pub surface: Option<&'a JobMeasurement>,
    pub grid: Option<&'a JobMeasurement>,
    pub contacts: Option<&'a JobMeasurement>,
    /// Tools measured at the tool sensor, in the order measured.
    pub tools: Vec<&'a JobMeasurement>,
}

/// The job, the setup it runs and where it is: everything the stages and prompts read.
pub struct Run<'a> {
    pub job: Option<&'a JobState>,
    pub kind: JobKind<'a>,
    pub subject: Option<Subject<'a>>,
    pub transfer: Status,
    pub operations: Vec<OperationStage<'a>>,
    pub finish: Status,
    /// The operation the job is in (active or waiting), an index into `operations`.
    pub current: Option<usize>,
}

impl<'a> Run<'a> {
    pub fn of(state: &'a AppState) -> Self {
        let job = state.machine.snapshot.job.as_ref();
        let subject = subject(state, job);
        let kind = job.map_or(JobKind::Idle, |job| kind_of(job, subject.as_ref()));
        let mut run = Run {
            job,
            kind,
            subject,
            transfer: Status::Pending,
            operations: Vec::new(),
            finish: Status::Pending,
            current: None,
        };
        run.place();
        let start = match job {
            Some(job) => job.program.start.map(|start| start.line),
            None => crate::app_core::run::start_line(state),
        };
        run.skip_before(start);
        run
    }

    /// Operations that end before the line the run starts from are never played.
    fn skip_before(&mut self, line: Option<u64>) {
        let (Some(line), Some(subject)) = (line, &self.subject) else { return };
        let Some(data) = subject.data else { return };
        for stage in &mut self.operations {
            let span = subject.span_index(stage.operation).and_then(|index| data.operations.get(index));
            if span.is_some_and(|span| u64::from(span.last_line) < line) {
                stage.status = Status::Skipped;
            }
        }
    }

    /// The statuses of every stage.
    fn place(&mut self) {
        let Some(job) = self.job else {
            self.operations = self.pending_operations();
            return;
        };
        let reached = self.reached(job);
        let around = |reached: isize, current: Status, after: Status| {
            move |index: usize| match (index as isize).cmp(&reached) {
                std::cmp::Ordering::Less => Status::Done,
                std::cmp::Ordering::Equal => current,
                std::cmp::Ordering::Greater => after,
            }
        };
        let (transfer, finish, status): (_, _, Box<dyn Fn(usize) -> Status>) = match self.kind {
            JobKind::Idle => (Status::Pending, Status::Pending, Box::new(|_| Status::Pending)),
            JobKind::Transferring(_) => (Status::Active, Status::Pending, Box::new(|_| Status::Pending)),
            JobKind::Running => {
                (Status::Done, Status::Pending, Box::new(around(reached, Status::Active, Status::Pending)))
            }
            JobKind::WaitingTool(_)
            | JobKind::WaitingReview(..)
            | JobKind::PausedBeforeOperation(..)
            | JobKind::PausedProgram(..)
            | JobKind::Held => {
                (Status::Done, Status::Pending, Box::new(around(reached, Status::Waiting, Status::Pending)))
            }
            JobKind::Finishing { .. } => (Status::Done, Status::Active, Box::new(|_| Status::Done)),
            JobKind::Ended(JobPhase::Completed) => (Status::Done, Status::Done, Box::new(|_| Status::Done)),
            JobKind::Ended(phase) => {
                let ended = match phase {
                    JobPhase::Stopped => Status::Stopped,
                    _ => Status::Failed,
                };
                // Without a reported line the program never started: the transfer is where it ended.
                match job.progress {
                    None => (ended, Status::Skipped, Box::new(|_| Status::Skipped)),
                    Some(_) => (Status::Done, ended, Box::new(around(reached, ended, Status::Skipped))),
                }
            }
        };
        self.transfer = transfer;
        self.finish = finish;
        for (index, stage) in self.operations.iter_mut().enumerate() {
            stage.status = status(index);
        }
        self.current =
            self.operations.iter().position(|stage| matches!(stage.status, Status::Active | Status::Waiting));
    }

    fn pending_operations(&self) -> Vec<OperationStage<'a>> {
        let Some(subject) = &self.subject else { return Vec::new() };
        subject
            .setup
            .operations
            .iter()
            .filter(|operation| !operation.suppressed)
            .map(|operation| OperationStage {
                operation,
                status: Status::Pending,
                surface: None,
                grid: None,
                contacts: None,
                tools: Vec::new(),
            })
            .collect()
    }

    /// The operations the machine has reached and what it measured in each:
    /// the reported line moves only with feed moves, so probing and tool changes are placed by
    /// what they report, in order, from the operation reached so far. Fills `operations` and
    /// returns the index reached, -1 for none.
    fn reached(&mut self, job: &'a JobState) -> isize {
        self.operations = self.pending_operations();
        let Some(subject) = &self.subject else { return -1 };
        let stages = &mut self.operations;
        let tasks: Vec<Option<ProbingTask>> =
            stages.iter().map(|stage| subject.task(stage.operation)).collect();
        let changes: Vec<Vec<i64>> = stages.iter().map(|stage| subject.changes_to(stage.operation)).collect();
        let mut taken: HashSet<(String, usize)> = HashSet::new();
        // The machine reports touches in order, without an operation id for surface,
        // grid and tool measurements. Never match them to a skipped stage.
        let first = job.program.start.zip(subject.data).map_or(0, |(start, data)| {
            stages
                .iter()
                .position(|stage| {
                    subject
                        .span_index(stage.operation)
                        .and_then(|index| data.operations.get(index))
                        .is_some_and(|span| u64::from(span.last_line) >= start.line)
                })
                .unwrap_or(stages.len())
        });
        let mut reached: isize = -1;
        let mut place = |key: String, fits: &dyn Fn(usize) -> bool, reached: &mut isize| {
            let from = first.max((*reached).max(0) as usize);
            for index in from..stages.len() {
                if fits(index) && !taken.contains(&(key.clone(), index)) {
                    taken.insert((key, index));
                    *reached = index as isize;
                    return Some(index);
                }
            }
            None
        };
        let mut measured: Vec<(usize, &'a JobMeasurement)> = Vec::new();
        for measurement in &job.measurements {
            let index = match measurement {
                JobMeasurement::Grid { .. } => place(
                    "grid".into(),
                    &|at| tasks.get(at).copied().flatten() == Some(ProbingTask::Grid),
                    &mut reached,
                ),
                // The job names the operation that made them.
                JobMeasurement::Contacts { operation, .. } => {
                    let index = operation
                        .as_deref()
                        .and_then(|id| stages.iter().position(|stage| stage.operation.id.as_str() == id));
                    if let Some(index) = index {
                        reached = reached.max(index as isize);
                    }
                    index
                }
                JobMeasurement::Touch { target: TouchTarget::Surface, .. } => place(
                    "surface".into(),
                    &|at| tasks.get(at).copied().flatten() == Some(ProbingTask::SingleSurface),
                    &mut reached,
                ),
                JobMeasurement::Touch { tool: Some(tool), .. } => {
                    let tool = *tool;
                    place(
                        format!("tool-{tool}"),
                        &|at| changes.get(at).is_some_and(|tools| tools.contains(&tool)),
                        &mut reached,
                    )
                }
                JobMeasurement::Touch { .. } => None,
            };
            if let Some(index) = index {
                measured.push((index, measurement));
            }
        }
        if let JobKind::WaitingTool(wait) = self.kind
            && let Some(tool) = wait.requested_tool
        {
            let from = first.max(reached.max(0) as usize);
            if let Some(index) =
                (from..stages.len()).find(|&at| changes.get(at).is_some_and(|tools| tools.contains(&tool)))
            {
                reached = reached.max(index as isize);
            }
        }
        let at_line = |line: u32| operation_at(subject, stages, line);
        let point = match self.kind {
            JobKind::WaitingReview(_, point) | JobKind::PausedBeforeOperation(point) => Some(point),
            JobKind::PausedProgram(_, point) => point,
            _ => None,
        };
        if let Some(point) = point {
            reached = reached.max(at_line(point.line));
        }
        // Past a pause it resumed from, the machine plays on where the reported line does not show.
        if let Some(line) = played_line(reported_line(job), job, subject.data) {
            reached = reached.max(at_line(line));
        }
        for (index, measurement) in measured {
            let Some(stage) = stages.get_mut(index) else { continue };
            match measurement {
                JobMeasurement::Touch { target: TouchTarget::Surface, .. } => {
                    stage.surface = Some(measurement)
                }
                JobMeasurement::Touch { .. } => stage.tools.push(measurement),
                JobMeasurement::Grid { .. } => stage.grid = Some(measurement),
                JobMeasurement::Contacts { .. } => stage.contacts = Some(measurement),
            }
        }
        reached
    }
}

fn subject<'a>(state: &'a AppState, job: Option<&JobState>) -> Option<Subject<'a>> {
    match job {
        // A job this window did not start shows no setup.
        Some(job) => state.job.session.as_ref().filter(|session| session.id == job.id).map(|session| {
            Subject { setup: &session.setup, data: Some(&session.data), tools: &session.tools }
        }),
        None => {
            let outline = &state.workspace.outline;
            let plate = outline.selected_setup()?;
            let data = state.toolpaths.get(&plate.id).and_then(|slot| slot.ready()).map(|data| &**data);
            Some(Subject { setup: plate, data, tools: &outline.tools })
        }
    }
}

/// The situation a job is in.
pub fn kind_of<'a>(job: &'a JobState, subject: Option<&Subject<'_>>) -> JobKind<'a> {
    match job.phase {
        // A program sent as parts keeps running while its next part starts.
        JobPhase::Starting if job.progress.is_some() => JobKind::Running,
        JobPhase::Starting => JobKind::Transferring(TransferStep::Starting),
        JobPhase::Preparing => JobKind::Transferring(TransferStep::Preparing),
        JobPhase::Uploading => JobKind::Transferring(TransferStep::Uploading),
        JobPhase::Verifying => JobKind::Transferring(TransferStep::Verifying),
        JobPhase::Running | JobPhase::Reconnecting => JobKind::Running,
        JobPhase::Paused => paused_kind(job, subject),
        JobPhase::Finishing => JobKind::Finishing { cleaning: false },
        JobPhase::Cleaning => JobKind::Finishing { cleaning: true },
        phase => JobKind::Ended(phase),
    }
}

fn paused_kind<'a>(job: &'a JobState, subject: Option<&Subject<'_>>) -> JobKind<'a> {
    let Some(wait) = job.wait.as_ref() else { return JobKind::Held };
    match wait.reason {
        WaitReason::ToolChange => return JobKind::WaitingTool(wait),
        WaitReason::Hold => return JobKind::Held,
        WaitReason::ProgramPause => {}
    }
    let point = subject
        .and_then(|subject| subject.data)
        .zip(wait.line.map(program_line))
        .and_then(|(data, line)| pause_point_at(&data.pause_points, &job.program.pause_lines, line));
    match point {
        Some(point) if point.reason == PauseReason::Review => JobKind::WaitingReview(wait, point),
        Some(point) if point.reason == PauseReason::StopBefore => JobKind::PausedBeforeOperation(point),
        point => JobKind::PausedProgram(wait, point),
    }
}

/// The compiled pause the machine waits at: the latest point at or before the reported line + 1
/// (the player may report the line before it). A dialect pause line after that point is a
/// different pause that no compiled point explains .
fn pause_point_at(points: &[PausePoint], pause_lines: &[u64], line: u32) -> Option<PausePoint> {
    let found = points.iter().take_while(|point| point.line <= line + 1).last().copied()?;
    let other =
        pause_lines.iter().any(|&pause| pause > u64::from(found.line) && pause <= u64::from(line) + 1);
    (!other).then_some(found)
}

/// The furthest line a job is known to play: the line it reports (`reported`) or, once it resumed
/// from a program pause, the first line after the pause that moves the machine. The reported line
/// moves only with feed moves, so after a pause it stays on the line before it while probing,
/// rapids and tool changes run.
pub fn played_line(reported: Option<u32>, job: &JobState, data: Option<&ToolpathData>) -> Option<u32> {
    let (Some(resumed), Some(data)) = (job.resumed_line.map(program_line), data) else { return reported };
    let lines = &data.line;
    let at = lines.partition_point(|&line| line < resumed);
    let next = lines.get(at).copied().unwrap_or(resumed);
    Some(reported.unwrap_or(0).max(next))
}

/// The stage whose lines hold `line`, or hold the next one (a player reports the line before a
/// pause); -1 for none.
fn operation_at(subject: &Subject<'_>, stages: &[OperationStage<'_>], line: u32) -> isize {
    let Some(data) = subject.data else { return -1 };
    let holds = |at: u32| {
        stages.iter().position(|stage| {
            data.operations
                .iter()
                .find(|span| span.id == stage.operation.id)
                .is_some_and(|span| at >= span.first_line && at <= span.last_line)
        })
    };
    holds(line).or_else(|| holds(line + 1)).map_or(-1, |index| index as isize)
}
