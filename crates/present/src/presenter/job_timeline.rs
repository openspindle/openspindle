//! The job timeline (P26): the program's steps and ticks, made once
//! per program, and where the cursor is: the preview's line, or the line of this window's job
//! while the timeline follows it. Times are the plan's as its machine's planner runs it
//! (`PlanTiming::basis`), or the nominal pace where it has none.

use std::sync::Arc;

use openspindle_app::{AppState, Command, JobCmd, PlanTiming, PlaybackCmd, ToolpathSlot, availability};
use openspindle_ports::{PauseReason, ProgramEventKind, SectionKind, TimingBasis, ToolpathData};

use super::{action, job_line};
use openspindle_app::job::progress::played_line;

use crate::format::clock_text;
use crate::vm::{
    HeaderVm, ScrubberVm, SelectFieldVm, Severity, StatusLineVm, StatusVm, Steps, TickVm, TimelineVm,
};

/// Playback runs the moves at their feeds: real time, or faster for long programs.
const SPEEDS: [f32; 9] = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];

/// The slowest rate the time left is reckoned at: a tenth of the plan's.
const SLOWEST_RATE: f64 = 0.1;

/// The steps of the program shown last.
#[derive(Default)]
pub(super) struct TimelineMemo(Option<(Arc<ToolpathData>, Arc<Steps>)>);

impl TimelineMemo {
    pub(super) fn vm(&mut self, state: &AppState) -> TimelineVm {
        let slot = state.selected_toolpath();
        let data = slot.and_then(ToolpathSlot::ready);
        let steps = match (data, &self.0) {
            (Some(data), Some((held, steps))) if Arc::ptr_eq(held, data) => Arc::clone(steps),
            (Some(data), _) => {
                let steps = Arc::new(steps_of(data));
                self.0 = Some((Arc::clone(data), Arc::clone(&steps)));
                steps
            }
            (None, _) => {
                self.0 = None;
                Arc::new(Steps::default())
            }
        };
        vm(state, data, slot.and_then(|slot| slot.timing.as_deref()), steps)
    }
}

fn vm(
    state: &AppState,
    data: Option<&Arc<ToolpathData>>,
    timing: Option<&PlanTiming>,
    steps: Arc<Steps>,
) -> TimelineVm {
    let playback = &state.job.playback;
    let count = u32::try_from(steps.lines.len()).unwrap_or(u32::MAX);
    let target = target(state);
    let following = target.as_ref().filter(|target| !target.detached);
    // The cursor: the followed job's line, else the preview's step; the whole program on show
    // sits at the end.
    let cursor = match (following, playback.frame) {
        (Some(target), _) => steps.step_for_line(target.line),
        (None, Some(frame)) => steps.step_for_line(frame.line),
        (None, None) => count,
    };
    let position = match cursor {
        0 => "Start".to_owned(),
        cursor => match steps.lines.get(cursor as usize - 1) {
            Some(line) => format!("Line {line}"),
            None => "Start".to_owned(),
        },
    };
    let eta = match (data, timing, following) {
        (Some(data), Some(timing), Some(target)) if target.active => {
            Some(remaining(state, data, timing, target.line))
        }
        (_, _, Some(_)) => None,
        (Some(data), Some(timing), None) => Some(Eta {
            seconds: f64::from(timing.total_s),
            tool_changes: tool_changes_after(data, 0),
            remaining: false,
        }),
        _ => None,
    };
    let title = match following {
        Some(target) if target.active => "Live Position",
        Some(_) => "End of Job",
        None => "Toolpath Preview",
    };
    let title_hint = eta.and(timing).map(|timing| timing_hint(timing.basis));
    let title = match eta {
        Some(eta) => format!("{title} · {}", eta_text(eta)),
        None => title.to_owned(),
    };
    let back = target.filter(|target| target.detached).map(|target| {
        let label = match target.active {
            true => "Back to Live",
            false => "Back to Job Position",
        };
        action(state, label, Command::Job(JobCmd::BackToLive))
    });
    let seek_availability = availability(state, &Command::Playback(PlaybackCmd::SeekLine(0)));
    let scrubber = ScrubberVm { cursor, availability: seek_availability.into(), steps };
    let toggle_label = match playback.playing {
        true => "Pause Preview",
        false => "Play Preview",
    };
    let mut header =
        HeaderVm::new(title).with_status(StatusVm::Line(StatusLineVm::new(Severity::Info, position)));
    if let Some(hint) = title_hint {
        header = header.with_hint(hint);
    }
    if let Some(back) = back {
        header = header.with_action(back);
    }
    TimelineVm {
        header,
        speed: SelectFieldVm::new(
            "Playback",
            SPEEDS
                .iter()
                .map(|&speed| action(state, speed_text(speed), Command::Playback(PlaybackCmd::Speed(speed))))
                .collect(),
            SPEEDS.iter().position(|&speed| speed == playback.speed),
        ),
        start: action(state, "Go to Program Start", scrubber.seek(0)),
        toggle: action(state, toggle_label, Command::Playback(PlaybackCmd::Toggle)),
        playing: playback.playing,
        end: action(state, "Go to Program End", scrubber.seek(count)),
        percent: match count {
            0 => "0%".to_owned(),
            count => format!("{}%", (100.0 * f64::from(cursor) / f64::from(count)).round()),
        },
        scrubber,
    }
}

/// What a plan's times are estimated from, as the tooltip of a time shown.
pub(crate) fn timing_hint(basis: Option<TimingBasis>) -> &'static str {
    match basis {
        Some(TimingBasis::MachineConfiguration) => {
            "Estimated from the connected machine's own motion settings: rates capped per axis, \
             acceleration and cornering, dwells, spindle start and stop delays, and the moves its \
             firmware makes for tool changes and probing. Waiting for you at a tool change or a \
             pause is not counted."
        }
        Some(TimingBasis::FirmwareDefaults) => {
            "Estimated from the motion settings the machine's firmware ships with, until a connected \
             machine's own are read: rates capped per axis, acceleration and cornering, dwells, \
             spindle start and stop delays, and the moves its firmware makes for tool changes and \
             probing. Waiting for you at a tool change or a pause is not counted."
        }
        None => "Estimated at a nominal pace: feeds at 25 mm/s and rapids at 100 mm/s.",
    }
}

/// "1×", "0.25×".
fn speed_text(speed: f32) -> String {
    format!("{speed}×")
}

/// This window's job as the timeline follows it.
struct Target {
    /// The line it plays.
    line: u32,
    /// False once it ended: its last line stays on show until Dismiss.
    active: bool,
    /// The user scrubbed away from it.
    detached: bool,
}

/// The job on the machine that this window's latest Run sent for the selected setup, while that
/// setup's plan is still the program it sent, once it reports progress, while running and after it
/// ended.
fn target(state: &AppState) -> Option<Target> {
    let snapshot = &state.machine.snapshot;
    let job = snapshot.job.as_ref().filter(|job| job.progress.is_some())?;
    let run = state.job.last_run.as_ref()?;
    let selected = state.workspace.outline.selected.as_ref()?;
    let session = state.job.session.as_ref().filter(|session| session.id == job.id)?;
    let data = state.toolpaths.get(selected)?.ready().filter(|data| data.program == session.data.program)?;
    if job.id != run.id || *selected != run.setup {
        return None;
    }
    let line = played_line(job_line(&state.machine.snapshot, job), job, Some(data))?;
    let detached = state.job.detached_from.as_deref() == Some(job.id.as_str());
    Some(Target { line, active: job.is_active(), detached })
}

/// The line of this window's job the views show while they follow it: running or ended, not
/// scrubbed away from. None after Dismiss, for another job, or while the user scrubbed.
pub(super) fn followed_line(state: &AppState) -> Option<u32> {
    target(state).filter(|target| !target.detached).map(|target| target.line)
}

/// How long the plan takes from a point on, and the manual tool changes on the way.
#[derive(Clone, Copy)]
struct Eta {
    seconds: f64,
    tool_changes: usize,
    /// From where the machine is, while a job is followed; else the whole plan.
    remaining: bool,
}

/// The time left from `line`, at the rate the machine goes: its feed override.
fn remaining(state: &AppState, data: &ToolpathData, timing: &PlanTiming, line: u32) -> Eta {
    let at = data.line.partition_point(|&l| l < line);
    let from = timing.start_of(u32::try_from(at).unwrap_or(u32::MAX));
    let telemetry = state.machine.snapshot.telemetry.as_ref();
    let rate = telemetry.and_then(|t| t.feed_override).map_or(1.0, |o| o / 100.0);
    Eta {
        seconds: f64::from(timing.total_s - from) / rate.max(SLOWEST_RATE),
        tool_changes: tool_changes_after(data, line),
        remaining: true,
    }
}

/// The changes to a different tool the program makes after `line`: the tool loaded first, and a
/// change to the tool already in the spindle, are not changes.
fn tool_changes_after(data: &ToolpathData, line: u32) -> usize {
    let mut changes = data.sections.iter().filter(|section| section.kind == SectionKind::ToolChange);
    let Some(first) = changes.clone().next() else { return 0 };
    let mut current = first.tool;
    let mut count = 0;
    for section in changes.by_ref() {
        if section.first_line <= line {
            current = section.tool;
        } else if section.tool != current {
            current = section.tool;
            count += 1;
        }
    }
    count
}

/// "12:34 left + 2 tool changes".
fn eta_text(eta: Eta) -> String {
    let time = match eta.remaining {
        true => format!("{} left", clock_text(eta.seconds)),
        false => clock_text(eta.seconds),
    };
    match eta.tool_changes {
        0 => time,
        1 => format!("{time} + 1 tool change"),
        n => format!("{time} + {n} tool changes"),
    }
}

// ---------------------------------------------------------------------------------------------
// Steps and ticks

/// What starts at a line, before its step is known.
struct Mark {
    line: u32,
    operation: bool,
    label: String,
}

/// The program's steps (its lines that run, up to its end) and ticks where its operations'
/// sections, the pauses compiling adds, spindle changes and the end are.
/// Probe grids are one step each until the plan reports their points.
fn steps_of(data: &ToolpathData) -> Steps {
    let runs = &data.steps;
    let mut marks = Vec::new();
    for section in data.sections.iter() {
        let kind = section.kind;
        if matches!(kind, SectionKind::Metadata | SectionKind::Setup | SectionKind::End) {
            continue;
        }
        // Operation headings may be comments: the tick goes on the first line that runs.
        let at = runs.partition_point(|&line| line < section.first_line);
        let Some(&line) = runs.get(at).filter(|&&line| line <= section.last_line) else { continue };
        let operation = data.operations.get(section.operation as usize).map(|op| op.name.as_str());
        let label = match operation {
            Some(name) if !name.is_empty() && !section.name.is_empty() => {
                format!("{name} · {}", section.name)
            }
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => section.name.clone(),
        };
        marks.push(Mark { line, operation: kind == SectionKind::Toolpath, label });
    }
    for point in data.pause_points.iter().filter(|point| point.reason == PauseReason::StopBefore) {
        marks.push(Mark { line: point.line, operation: false, label: "Pause (M0)".to_owned() });
    }
    // Stable: a line's marks keep their order.
    marks.sort_by_key(|mark| mark.line);

    let mut steps = Steps::default();
    let mut next_mark = 0;
    let mut next_event = 0;
    for &line in runs.iter() {
        steps.lines.push(line);
        let step = u32::try_from(steps.lines.len()).unwrap_or(u32::MAX);
        let mut tick = |operation: bool, label: &str| {
            steps.ticks.push(TickVm { step, line, operation, title: format!("{label} · Line {line}") });
        };
        while next_mark < marks.len() && marks[next_mark].line <= line {
            let mark = &marks[next_mark];
            if mark.line == line {
                tick(mark.operation, &mark.label);
            }
            next_mark += 1;
        }
        let first = next_event;
        while next_event < data.events.len() && data.events[next_event].line <= line {
            next_event += 1;
        }
        let events = &data.events[first..next_event];
        if events.iter().any(|event| event.line == line && event.kind == ProgramEventKind::ProgramEnd) {
            tick(false, "Program End");
        }
        for event in events.iter().filter(|event| event.line == line) {
            match event.kind {
                ProgramEventKind::SpindleOn { counterclockwise: false } => tick(false, "Spindle on (M3)"),
                ProgramEventKind::SpindleOn { counterclockwise: true } => tick(false, "Spindle on (M4)"),
                ProgramEventKind::SpindleOff => tick(false, "Spindle Off"),
                ProgramEventKind::ProgramEnd => {}
            }
        }
    }
    steps
}
