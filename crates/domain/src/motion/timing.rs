//! When each move of a plan starts and how fast it goes, as the machine's planner runs them
//!
//! Generic: every number comes from the machine's `MachineLimits`, which its machine definition sets.

use super::kinematics::trapezoid_duration;
use super::limits::MachineLimits;
use super::planner::{
    BlockPlanner, Direction, PlannedBlock, PlannerInput, arc_junction, capped_acceleration, capped_rate,
    chord_slots, junction_deviation, line_slots,
};
use super::types::{MOVE_KIND, PlanTiming, TimingInput};

/// Moves shorter than this (mm) make no block (Robot::append_milestone).
const MIN_LENGTH: f64 = 1e-5;
/// How long the player takes to read a program line, in seconds: the Z1 simulator's `lineMs`.
const LINE_READ: f64 = 0.002;

/// Move `index`'s ends.
fn ends(input: &TimingInput, index: usize) -> ([f64; 3], [f64; 3]) {
    let at = index * 3;
    let point = |points: &[f32]| -> [f64; 3] {
        std::array::from_fn(|axis| points.get(at + axis).copied().map_or(0.0, f64::from))
    };
    (point(&input.from), point(&input.to))
}

/// A move's unit direction, of its `length`.
fn direction_of(input: &TimingInput, index: usize, length: f64) -> Direction {
    let (from, to) = ends(input, index);
    std::array::from_fn(|axis| (to[axis] - from[axis]) / length)
}

/// The radius of the arc two chords of it on the same line turn on, from the angle between them;
/// None when they do not turn.
fn turn_radius(input: &TimingInput, lengths: &[f64], before: Option<usize>, after: usize) -> Option<f64> {
    let before = before?;
    let kind = |index: usize| input.kind.get(index).copied();
    if after >= input.count
        || kind(before) != Some(MOVE_KIND.arc)
        || kind(after) != Some(MOVE_KIND.arc)
        || input.line.get(before) != input.line.get(after)
        || lengths[before] < MIN_LENGTH
        || lengths[after] < MIN_LENGTH
    {
        return None;
    }
    let [ax, ay, az] = direction_of(input, before, lengths[before]);
    let [bx, by, bz] = direction_of(input, after, lengths[after]);
    let angle = (ax * bx + ay * by + az * bz).clamp(-1.0, 1.0).acos();
    if angle < 1e-6 {
        return None;
    }
    Some((lengths[before] + lengths[after]) / 2.0 / (2.0 * (angle / 2.0).sin()))
}

/// Whether the player streams a move from the program, so that the queue waits to fill before it
/// starts: not a probe's search nor a routine's move, which the firmware starts at once
/// (Conveyor::wait_for_idle). A routine's moves share their block's line, which a program's own
/// move, other than an arc's chords, has to itself.
fn streamed(input: &TimingInput, index: usize) -> bool {
    let kind = input.kind.get(index).copied();
    if kind == Some(MOVE_KIND.probe) {
        return false;
    }
    if kind == Some(MOVE_KIND.arc) {
        return true;
    }
    let line = input.line.get(index);
    let previous = index.checked_sub(1).and_then(|before| input.line.get(before));
    line != previous && (index + 1 >= input.count || line != input.line.get(index + 1))
}

/// How long each move takes and how fast it goes, as the planner ran its blocks.
struct Speeds {
    duration: Vec<f32>,
    entry: Vec<f32>,
    cruise: Vec<f32>,
    exit: Vec<f32>,
    accel: Vec<f32>,
    nominal: Vec<f32>,
}

impl Speeds {
    fn new(count: usize) -> Self {
        let zeros = || vec![0.0f32; count];
        Self {
            duration: zeros(),
            entry: zeros(),
            cruise: zeros(),
            exit: zeros(),
            accel: zeros(),
            nominal: zeros(),
        }
    }

    /// A block the machine ran: its move's speeds and time.
    fn record(&mut self, block: &PlannedBlock<usize>) {
        let index = block.payload;
        if index >= self.duration.len() {
            return;
        }
        let trapezoid = block.trapezoid;
        self.entry[index] = trapezoid.entry as f32;
        self.cruise[index] = trapezoid.cruise as f32;
        self.exit[index] = trapezoid.exit as f32;
        self.accel[index] = trapezoid.accel as f32;
        self.nominal[index] = (block.nominal * 60.0) as f32;
        self.duration[index] = trapezoid_duration(&trapezoid) as f32;
    }
}

/// When each move of a plan starts and how fast it goes, as the machine's planner runs them
/// (`BlockPlanner`): its rate as the machine's limits cap it, its junctions by the junction
/// deviation, and its speeds planned over a full queue, which empties where the plan drains. A
/// probe's search stops at its touch without slowing down. Dwells come before the moves they
/// stand before, and after a drain the queue waits to fill before a streamed move.
pub fn time_plan(input: &TimingInput, limits: &MachineLimits) -> PlanTiming {
    let count = input.count;
    let mut start = vec![0.0f64; count];
    let mut speeds = Speeds::new(count);
    let mut slots = vec![0.0f64; count];
    let lengths: Vec<f64> = (0..count)
        .map(|index| {
            let (from, to) = ends(input, index);
            (to[0] - from[0]).hypot(to[1] - from[1]).hypot(to[2] - from[2])
        })
        .collect();
    let kind = |index: usize| input.kind.get(index).copied();
    let flag = |values: &[u8], index: usize| values.get(index).is_some_and(|value| *value != 0);

    let mut planner = BlockPlanner::<usize>::new(limits);
    for index in 0..count {
        let length = lengths[index];
        let probe = kind(index) == Some(MOVE_KIND.probe);
        let after_probe = index > 0 && kind(index - 1) == Some(MOVE_KIND.probe);
        // A probe's search waits for the queue to empty, and the moves after it for its touch.
        if flag(&input.drain_before, index) || probe || after_probe {
            while let Some(block) = planner.take() {
                speeds.record(&block);
            }
        }
        let requested = f64::from(input.rate.get(index).copied().unwrap_or(0.0)).max(1.0) / 60.0;
        if length < MIN_LENGTH {
            speeds.nominal[index] = (capped_rate([0.0; 3], requested, limits) * 60.0) as f32;
            speeds.accel[index] = limits.acceleration as f32;
            continue;
        }
        let direction = direction_of(input, index, length);
        let mut junction = f64::INFINITY;
        let mut blocks = line_slots(length, limits);
        if kind(index) == Some(MOVE_KIND.arc) {
            // Inside an arc the firmware's chords, not these, turn into one another.
            let turning = turn_radius(input, &lengths, index.checked_sub(1), index);
            let radius = turning.or_else(|| turn_radius(input, &lengths, Some(index), index + 1));
            if let Some(turning) = turning {
                junction = arc_junction(
                    turning,
                    capped_acceleration(direction, limits),
                    junction_deviation(direction, limits),
                    limits,
                );
            }
            if let Some(radius) = radius {
                blocks = chord_slots(length, radius, limits);
            }
        }
        if probe {
            blocks = 1.0;
        }
        slots[index] = blocks;
        let r#move = PlannerInput {
            length,
            start: direction,
            end: direction,
            rate: requested,
            radius: None,
            junction,
            slots: blocks,
            instant: probe,
            payload: index,
        };
        while !planner.append(r#move) {
            match planner.take() {
                Some(block) => speeds.record(&block),
                // An empty queue takes any block: nothing is left to make room.
                None => break,
            }
        }
    }
    while let Some(block) = planner.take() {
        speeds.record(&block);
    }

    // After a drain the queue waits to fill before it starts (Conveyor::check_queue): for the
    // player to read up to the move that fills it or the next block that drains it, which makes it
    // start at once, but no longer than its delay.
    let line = |index: usize| f64::from(input.line.get(index).copied().unwrap_or(0));
    let restart = |index: usize| {
        let mut ahead = 0.0;
        let mut read = line(index);
        for (next, blocks) in slots.iter().enumerate().skip(index) {
            if next > index && flag(&input.drain_before, next) {
                read = read.max(line(next) - 1.0);
                break;
            }
            ahead += blocks;
            read = line(next);
            if ahead >= limits.queue_size as f64 {
                break;
            }
        }
        limits.queue_delay.min(LINE_READ * (read - line(index) + 1.0))
    };
    let mut time = 0.0f64;
    for index in 0..count {
        time += f64::from(input.dwell_before.get(index).copied().unwrap_or(0.0));
        if flag(&input.drain_before, index) && slots[index] > 0.0 && streamed(input, index) {
            time += restart(index);
        }
        start[index] = time;
        time += f64::from(speeds.duration[index]);
    }
    let Speeds { duration, entry, cruise, exit, accel, nominal } = speeds;
    PlanTiming { start, duration, entry, cruise, exit, accel, nominal, total: time + input.dwell_after_last }
}
