//! A program's moves as the machine's planner times them (the timing part):
//! where the machine stops between moves, the dwells its blocks make, and the rate each move
//! asks for by the machine's limits.

use openspindle_nc::block::read_nc_block;

use super::limits::{MachineLimits, MotionModel, MotionStop, NcWordLike};
use super::timing::time_plan;
use super::types::{MOVE_KIND, MoveKind, PlanTiming, TimingInput};
use openspindle_nc::gcode::{DefaultRate, GCodeSegment, MAX_PROGRAM_LINES};

/// A block that stops the machine between moves (`MotionModel::stop`), at its line.
struct LineStop {
    line: usize,
    stop: MotionStop,
}

/// Whether a block ends the program, as M2 and M30 end its parse.
fn ends_program(words: &[NcWordLike]) -> bool {
    words.iter().any(|word| word.letter == 'M' && (word.value == 2.0 || word.value == 30.0))
}

/// The blocks of a program that stop its machine between moves, in line order, as far as the
/// program runs: with the spindle each leaves on or off, which the next one's dwell depends on.
fn stops_of<'a>(
    lines: impl Iterator<Item = &'a str>,
    model: &MotionModel,
    limits: &MachineLimits,
) -> Vec<LineStop> {
    let mut stops = Vec::new();
    let mut spindle_on = false;
    for (index, text) in lines.enumerate().take(MAX_PROGRAM_LINES) {
        let block = read_nc_block(text);
        if block.problem.is_some() || block.words.is_empty() || block.message.is_some() {
            continue;
        }
        let words: Vec<NcWordLike> = block.words.iter().map(NcWordLike::from).collect();
        if let Some(stop) = (model.stop)(&words, spindle_on, limits) {
            if let Some(spindle) = stop.spindle {
                spindle_on = spindle;
            }
            stops.push(LineStop { line: index + 1, stop });
        }
        if ends_program(&words) {
            break;
        }
    }
    stops
}

/// What kind of move a program's move is: a probe's search, a rapid, an arc's chord or a feed.
fn kind_of(segment: &GCodeSegment) -> MoveKind {
    match segment {
        segment if segment.probing => MOVE_KIND.probe,
        segment if segment.rapid => MOVE_KIND.rapid,
        segment if segment.arc => MOVE_KIND.arc,
        _ => MOVE_KIND.feed,
    }
}

/// Whether two moves belong to one run of a routine: its block's, one after the other.
fn same_routine(segment: &GCodeSegment, other: Option<&GCodeSegment>) -> bool {
    segment.routine && other.is_some_and(|other| other.routine && other.line == segment.line)
}

/// The moves of a program read with its machine's firmware (`GCodeFirmware`), `segments`, as its
/// planner times them by `limits`, from the program's text (`lines`):
///
/// - Moves at a firmware's default rate (`GCodeSegment::default_rate`) run at the machine's, by
///   its limits, in the same proportion; the model's defaults are the rates the parse used.
/// - The machine stops where `model` has a block stop it (dwells, spindle starts and stops,
///   pauses, routines), before and after each probe search and around each routine.
/// - User waits (a manual tool change, a pause) are not timed.
pub fn timing_input<'a>(
    segments: &[GCodeSegment],
    lines: impl Iterator<Item = &'a str>,
    model: &MotionModel,
    limits: &MachineLimits,
) -> TimingInput {
    let count = segments.len();
    let mut input = TimingInput {
        count,
        from: Vec::with_capacity(count * 3),
        to: Vec::with_capacity(count * 3),
        kind: Vec::with_capacity(count),
        line: Vec::with_capacity(count),
        rate: Vec::with_capacity(count),
        overridable: Vec::with_capacity(count),
        drain_before: vec![0; count],
        dwell_before: vec![0.0; count],
        dwell_after_last: 0.0,
    };
    let stops = stops_of(lines, model, limits);
    let mut next_stop = 0;
    for (index, segment) in segments.iter().enumerate() {
        // Each block that stops the machine does so before the first move at or after its line.
        while let Some(LineStop { line, stop }) = stops.get(next_stop)
            && *line <= segment.line
        {
            next_stop += 1;
            if stop.drain {
                input.drain_before[index] = 1;
            }
            input.dwell_before[index] += stop.dwell as f32;
        }
        input.from.extend(segment.start.map(|value| value as f32));
        input.to.extend(segment.end.map(|value| value as f32));
        input.kind.push(kind_of(segment));
        input.line.push(u32::try_from(segment.line).unwrap_or(u32::MAX));
        let rate = match segment.default_rate {
            Some(DefaultRate::Seek) if model.defaults.seek > 0.0 => {
                limits.seek * segment.feed / model.defaults.seek
            }
            Some(DefaultRate::Feed) if model.defaults.feed > 0.0 => {
                limits.feed * segment.feed / model.defaults.feed
            }
            _ => segment.feed,
        };
        input.rate.push(rate as f32);
        input.overridable.push(u8::from(!segment.probing));
        // A probe search starts and ends with the queue empty, as a routine does.
        let previous = index.checked_sub(1).and_then(|before| segments.get(before));
        if segment.probing
            || previous.is_some_and(|previous| previous.probing)
            || (segment.routine && !same_routine(segment, previous))
            || previous.is_some_and(|previous| previous.routine && !same_routine(previous, Some(segment)))
        {
            input.drain_before[index] = 1;
        }
    }
    // Blocks after the last move stop the machine after it.
    input.dwell_after_last = stops.iter().skip(next_stop).map(|stop| stop.stop.dwell).sum();
    input
}

/// When each of a program's moves starts and how long the program takes, by `limits`
/// (`timing_input`, `time_plan`). User waits are not counted: a pause's and a manual tool
/// change's.
pub fn time_program<'a>(
    segments: &[GCodeSegment],
    lines: impl Iterator<Item = &'a str>,
    model: &MotionModel,
    limits: &MachineLimits,
) -> PlanTiming {
    time_plan(&timing_input(segments, lines, model, limits), limits)
}
