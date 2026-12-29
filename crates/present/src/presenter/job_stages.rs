//! The run stages: the run as stages, one card each, from the job the machine reports and the
//! setup as Run sent it. A stage keeps its card while it runs: its progress or prompt goes inside.

use openspindle_app::AppState;
use openspindle_app::job::progress::{
    JobKind, OperationStage, Run, Status, Subject, TransferStep, played_line, program_line, reported_line,
};
use openspindle_ports::ParamKey;
use openspindle_ports::{
    Axis, GridStatus, JobMeasurement, JobPhase, JobState, OperationOutline, ParamValue, ProbingTask,
};

use super::height_grid::height_grid;
use super::inspection::{inspection_badge, inspection_rows};
use super::job_prompts;
use crate::format::{clock_text, number_text};
use crate::icon::IconId;
use crate::vm::{
    AlertVariantVm, AlertVm, BadgeVm, HeightGridVm, JobStagesVm, OperationSettingsVm, ProgressVm,
    ReadingLead, ReadingVm, StageProgressVm, StageStatusVm, StageVm, TextRun,
};

pub(super) fn vm(state: &AppState) -> JobStagesVm {
    // The stages show before Run too: what will upload, run and finish.
    let run = Run::of(state);
    JobStagesVm { job: run.job.is_some(), stages: cards(&run, state) }
}

fn status_vm(status: Status) -> StageStatusVm {
    let (label, icon) = match status {
        Status::Pending => ("", Some(IconId::CircleDashed)),
        Status::Active => ("Running", None),
        Status::Waiting => ("Waiting", Some(IconId::CirclePause)),
        Status::Done => ("Done", Some(IconId::CircleCheck)),
        Status::Failed => ("Failed", Some(IconId::CircleX)),
        Status::Stopped => ("Stopped", Some(IconId::Square)),
        Status::Skipped => ("Skipped", Some(IconId::CircleMinus)),
    };
    StageStatusVm { label, icon, idle: matches!(status, Status::Pending | Status::Skipped) }
}

/// A stage that waits for the user, named by what it waits for.
fn waiting(label: &'static str, icon: IconId) -> StageStatusVm {
    StageStatusVm { label, icon: Some(icon), idle: false }
}

// ---------------------------------------------------------------------------------------------
// Cards

fn cards(run: &Run<'_>, state: &AppState) -> Vec<StageVm> {
    let mut cards = Vec::new();
    cards.push(upload(run));
    let mut prompt = match run.kind.in_operation() {
        true => prompt(run, state),
        false => None,
    };
    // The stage the job is in: the operation reached, else the first.
    let inside = run.current.or((!run.operations.is_empty()).then_some(0));
    if let Some(subject) = &run.subject {
        for (index, stage) in run.operations.iter().enumerate() {
            let mut card = operation_item(state, subject, stage);
            if Some(index) == inside
                && let Some(prompt) = prompt.take()
            {
                merge(&mut card, prompt);
            }
            cards.push(card);
        }
    }
    if let Some(prompt) = prompt {
        cards.push(prompt);
    }
    cards.push(finish(run));
    cards
}

fn upload(run: &Run<'_>) -> StageVm {
    let mut card = StageVm::new("upload", "Upload");
    card.set_status(status_vm(run.transfer));
    if let (Some(job), JobKind::Transferring(step)) = (run.job, run.kind) {
        card.set_status(StageStatusVm { label: transfer_label(step), icon: None, idle: false });
        card.transfer = transfer_fraction(job);
    }
    card
}

fn finish(run: &Run<'_>) -> StageVm {
    let mut card = StageVm::new("finish", "Finish");
    card.set_status(status_vm(run.finish));
    let Some(job) = run.job else { return card };
    match run.kind {
        JobKind::Finishing { cleaning } => {
            let label = match cleaning {
                true => "Bed Cleaning",
                false => "Running",
            };
            card.set_status(StageStatusVm { label, icon: None, idle: false });
            card.progress = progress(run, job, None);
            if job.overdue {
                card.alerts.push(titled(AlertVariantVm::Default, "Overdue"));
            }
            card.alerts.extend(faults(job));
        }
        JobKind::Ended(phase) => {
            card.set_status(outcome_status(phase));
            if let Some(error) = &job.error {
                card.alerts.push(alert(AlertVariantVm::Destructive, None, None, error));
            }
            card.progress = progress(run, job, None);
            card.alerts.extend(faults(job));
        }
        _ => {}
    }
    card
}

/// What the stage the job is in shows besides its own card: its progress, or what the job
/// waits for. Merged into that stage's card.
fn prompt(run: &Run<'_>, state: &AppState) -> Option<StageVm> {
    let job = run.job?;
    let title = run
        .current
        .and_then(|index| run.operations.get(index))
        .and_then(|stage| run.subject.as_ref().map(|subject| subject.title(stage.operation)));
    let within = title.as_deref();
    let mut card = StageVm::new("prompt", "");
    match run.kind {
        JobKind::Running => {
            card.set_status(status_vm(Status::Active));
            card.progress = progress(run, job, within);
            card.alerts.extend(faults(job));
        }
        JobKind::WaitingTool(wait) => {
            card.set_status(waiting(job_prompts::TOOL_CHANGE, IconId::Wrench));
            job_prompts::tool_change(run, wait, &mut card);
            card.progress = progress(run, job, within);
        }
        JobKind::WaitingReview(wait, _) => {
            card.set_status(waiting("Height Map Review", IconId::CirclePause));
            job_prompts::review_stage(state, wait, &mut card);
            card.progress = progress(run, job, within);
        }
        JobKind::PausedBeforeOperation(..) => {
            card.set_status(waiting("Pause Before", IconId::CirclePause));
            card.progress = progress(run, job, within);
        }
        JobKind::PausedProgram(wait, point) => {
            card.set_status(waiting("Program Pause", IconId::CirclePause));
            let line = point.map(|point| point.line).or(wait.line.map(program_line));
            if let Some(line) = line {
                card.facts.push(ReadingVm::new("Line", line.to_string(), ""));
            }
            card.progress = progress(run, job, within);
        }
        JobKind::Held => {
            card.set_status(waiting("Paused", IconId::CirclePause));
            card.progress = progress(run, job, within);
        }
        _ => return None,
    }
    // Without the setup the run is not split in operations: the card stands for the program.
    if run.subject.is_none() {
        card.header.title = "Program".to_owned();
    }
    Some(card)
}

/// Where the job is: its progress, the line and the time it has played, and the toolpath it is
/// in when that is not the card's own. `within` is the card's title; None for a card that is not
/// an operation's.
fn progress(run: &Run<'_>, job: &JobState, within: Option<&str>) -> Option<StageProgressVm> {
    let progress = job.progress?;
    let data = run.subject.as_ref().and_then(|subject| subject.data);
    let line = played_line(reported_line(job), job, data).unwrap_or_else(|| program_line(progress.line));
    let position = within.and_then(|title| {
        let section = run.subject.as_ref()?.section(line)?;
        (section != title).then(|| section.to_owned())
    });
    // A line that has not played is not shown.
    let bar = ProgressVm::percent("Current Program", progress.percent);
    let bar = match line {
        0 => bar,
        line => bar.with_ends(
            Some(ReadingVm::new("", format!("Line {line} of {}", job.program.line_count), "")),
            Some(ReadingVm::new("", clock_text(progress.elapsed_seconds), "")),
        ),
    };
    Some(StageProgressVm { bar, position })
}

fn operation_item(state: &AppState, subject: &Subject<'_>, stage: &OperationStage<'_>) -> StageVm {
    let results = results(state, subject, stage);
    let mut card = StageVm::new(stage.operation.id.to_string(), subject.title(stage.operation));
    card.set_status(status_vm(stage.status));
    card.description = results.description;
    card.settings = results.settings;
    card.facts = results.facts;
    card.verdict = results.verdict;
    card.grid = results.grid;
    card.alerts = results.alerts;
    card
}

/// What the stage the job is in shows besides its card's own: put into that card, whose title
/// stays.
fn merge(card: &mut StageVm, prompt: StageVm) {
    if prompt.has_status() {
        card.header.media = prompt.header.media;
        card.header.status = prompt.header.status;
        card.header.muted = prompt.header.muted;
    }
    if prompt.description.is_some() {
        card.description = prompt.description;
    }
    card.transfer = prompt.transfer;
    card.progress = prompt.progress;
    card.tool = prompt.tool;
    card.tool_details = prompt.tool_details;
    card.review = prompt.review;
    card.facts.extend(prompt.facts);
    card.alerts.extend(prompt.alerts);
}

// ---------------------------------------------------------------------------------------------
// Texts

/// What the upload is doing.
fn transfer_label(step: TransferStep) -> &'static str {
    match step {
        TransferStep::Preparing => "Preparing",
        TransferStep::Uploading => "Uploading",
        TransferStep::Verifying => "Verifying",
        TransferStep::Starting => "Starting",
    }
}

fn transfer_fraction(job: &JobState) -> Option<ProgressVm> {
    let transfer = job.transfer;
    let done = match job.phase {
        JobPhase::Uploading => transfer.uploaded_bytes,
        JobPhase::Verifying => transfer.verified_bytes,
        _ => return None,
    };
    match transfer.total_bytes {
        0 => None,
        total => Some(ProgressVm::percent("Upload Progress", done as f64 / total as f64 * 100.0)),
    }
}

/// How the job ended, as its Finish stage's status.
fn outcome_status(phase: JobPhase) -> StageStatusVm {
    let (label, icon) = match phase {
        JobPhase::Completed => ("Done", IconId::CircleCheck),
        JobPhase::Stopped => ("Stopped", IconId::Square),
        JobPhase::Unverified => ("Unverified", IconId::TriangleAlert),
        JobPhase::Lost => ("Connection Lost", IconId::TriangleAlert),
        _ => ("Failed", IconId::CircleX),
    };
    StageStatusVm { label, icon: Some(icon), idle: false }
}

pub(super) fn text(value: &str) -> Vec<TextRun> {
    vec![TextRun::Text(value.to_owned())]
}

/// A coordinate as the Device page's coordinates show it: to three decimals.
fn coordinate(value: f64) -> String {
    number_text(Some(value), 3)
}

/// A fact led by its axis' letter: "Stock Top", Z -76.170 mm.
fn axis_fact(label: impl Into<String>, axis: Axis, value: f64) -> ReadingVm {
    ReadingVm::new(label, coordinate(value), "mm").with_lead(ReadingLead::Axis(axis))
}

pub(super) fn alert(
    variant: AlertVariantVm,
    icon: Option<IconId>,
    title: Option<String>,
    description: &str,
) -> AlertVm {
    AlertVm { variant, icon, title, description: Some(description.to_owned()), ..AlertVm::default() }
}

/// An alert that is its title alone.
fn titled(variant: AlertVariantVm, title: &str) -> AlertVm {
    AlertVm {
        variant,
        icon: None,
        title: Some(title.to_owned()),
        description: None,
        action: None,
        ..AlertVm::default()
    }
}

/// The errors the machine reported for played lines, one row each.
fn faults(job: &JobState) -> Option<AlertVm> {
    if job.faults.is_empty() {
        return None;
    }
    let lines: Vec<String> = job
        .faults
        .iter()
        .map(|fault| match fault.line {
            Some(line) => format!("Line {line}: {}", fault.message),
            None => fault.message.clone(),
        })
        .collect();
    Some(alert(
        AlertVariantVm::Destructive,
        Some(IconId::TriangleAlert),
        Some("Errors".to_owned()),
        &lines.join("\n"),
    ))
}

// ---------------------------------------------------------------------------------------------
// An operation's results

struct Results {
    description: Option<Vec<TextRun>>,
    settings: Option<OperationSettingsVm>,
    facts: Vec<ReadingVm>,
    verdict: Option<BadgeVm>,
    grid: Option<HeightGridVm>,
    alerts: Vec<AlertVm>,
}

/// What the machine measured in an operation, or what it will do there, and what it sets.
fn results(state: &AppState, subject: &Subject<'_>, stage: &OperationStage<'_>) -> Results {
    let mut facts = Vec::new();
    let mut grid = None;
    let mut verdict = None;
    let mut alerts = Vec::new();
    if let Some(JobMeasurement::Contacts { contacts, .. }) = stage.contacts {
        facts.push(ReadingVm::new("Contacts", contacts.len().to_string(), ""));
        // The setup has one inspection, which these contacts are of.
        if subject.task(stage.operation) == Some(ProbingTask::Inspection)
            && let Some(report) = &state.job.inspection
        {
            facts.extend(inspection_rows(report));
            verdict = inspection_badge(report);
        }
    }
    if let Some(JobMeasurement::Touch { machine, .. }) = stage.surface {
        facts.push(axis_fact("Stock Top", Axis::Z, machine[2]));
        if !keeps_work_offset(stage.operation) {
            facts.push(axis_fact("Work Offset", Axis::Z, 0.0));
        }
    }
    if let Some(JobMeasurement::Grid {
        columns,
        rows,
        heights,
        x_coordinates,
        y_coordinates,
        range,
        status,
        ..
    }) = stage.grid
    {
        let measured = heights.iter().flatten().filter(|value| value.is_some()).count();
        if *status == GridStatus::Failed {
            alerts.push(titled(AlertVariantVm::Destructive, "Probing Failed"));
        }
        facts.push(ReadingVm::new("Grid", format!("{columns} × {rows}"), ""));
        if measured != (*columns * *rows) as usize {
            facts.push(ReadingVm::new("Measured", format!("{measured} / {}", columns * rows), ""));
        }
        if let Some(range) = range {
            facts.push(ReadingVm::new("Range", crate::format::millimetres_trimmed(*range), "mm"));
        }
        let axes = Some((x_coordinates.as_slice(), y_coordinates.as_slice()));
        grid = Some(height_grid(heights, axes, *columns, *rows, true, &[]));
    }
    for measurement in &stage.tools {
        if let JobMeasurement::Touch { tool, machine, .. } = measurement {
            facts.push(axis_fact(sensor_label(*tool), Axis::Z, machine[2]));
        }
    }
    Results {
        description: summary(subject, stage.operation),
        settings: settings(subject, stage.operation),
        facts,
        verdict,
        grid,
        alerts,
    }
}

/// Whether a probing operation only measures, keeping the machine's work offset: its Override WCS
/// is off (a method that always sets it shows it on).
fn keeps_work_offset(operation: &OperationOutline) -> bool {
    operation.params.iter().any(|row| {
        matches!(row.key, ParamKey::SingleSurfaceOverrideWcs | ParamKey::OriginOverrideWcs)
            && row.value == ParamValue::Bool(false)
    })
}

/// The tools the operation changes to ("T1 · Metal ball nose"); nothing for an operation that
/// changes none.
fn summary(subject: &Subject<'_>, operation: &OperationOutline) -> Option<Vec<TextRun>> {
    let mut numbers: Vec<i64> = Vec::new();
    for number in subject.changes_to(operation) {
        if !numbers.contains(&number) {
            numbers.push(number);
        }
    }
    let names: Vec<String> = numbers
        .iter()
        .map(|&number| {
            let (entry, tool) = subject.tool(number);
            let name = tool.map(|tool| tool.name.as_str()).or(entry.and_then(|entry| entry.name.as_deref()));
            match name {
                Some(name) => format!("T{number} · {name}"),
                None => format!("T{number}"),
            }
        })
        .collect();
    (!names.is_empty()).then(|| text(&names.join(", ")))
}

/// A tool measured at the tool setter, by its T number.
fn sensor_label(tool: Option<i64>) -> String {
    match tool {
        Some(number) => format!("T{number} Tool Setter"),
        None => "Tool Setter".to_owned(),
    }
}

/// What the operation sets the machine to; a mode the setup leaves to the machine is not shown.
fn settings(subject: &Subject<'_>, operation: &OperationOutline) -> Option<OperationSettingsVm> {
    let data = subject.data?;
    let settings = data.operations.iter().find(|span| span.id == operation.id)?.settings?;
    let row = |icon, value: String, unit: &str, hint: &str| {
        let mut reading = super::job_overlays::status_row(icon, value, hint);
        reading.unit = unit.to_owned();
        reading
    };
    let switch = |icon, on: Option<bool>, hint: &str| {
        on.map(|on| row(icon, if on { "On" } else { "Off" }.to_owned(), "", hint))
    };
    Some(OperationSettingsVm {
        spindle: settings
            .spindle
            .map(|range| row(IconId::RotateCw, range_text(range), "rpm", "Spindle Speed")),
        vacuum: switch(IconId::Fan, settings.vacuum, "Vacuum"),
        spindle_air: switch(IconId::Wind, settings.spindle_air, "Spindle Air"),
        feed: settings.feed.map(|range| row(IconId::Gauge, range_text(range), "mm/min", "Feed Rate")),
    })
}

fn value_text(value: f64) -> String {
    number_text(Some(value), usize::from(value.fract() != 0.0))
}

fn range_text([low, high]: [f64; 2]) -> String {
    match low == high {
        true => value_text(low),
        false => format!("{}–{}", value_text(low), value_text(high)),
    }
}
