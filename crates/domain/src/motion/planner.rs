//! A Smoothieware-style firmware's planner (Robot.cpp, Planner.cpp, Block.cpp, Conveyor.cpp), as
//! it works: each block's nominal speed and acceleration from the machine's limits, the
//! speed it may turn into the next block at (junction deviation), and the speeds it enters and
//! leaves each block at, planned backwards and forwards over the queue each time a block is
//! added. A block's speeds are final once the machine starts it. Lengths in millimetres, speeds
//! in mm/s, times in seconds.
//!
//! Generic: every number comes from the machine's `MachineLimits`, which its machine definition sets.

use super::kinematics::Trapezoid;
use super::limits::MachineLimits;

/// A unit direction, X Y Z.
pub type Direction = [f64; 3];

/// A move for the planner to queue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannerInput<T> {
    /// Along the move; more than 0.
    pub length: f64,
    /// The direction it starts in: the junction before it turns into it.
    pub start: Direction,
    /// The direction it ends in: the junction after it turns out of it. A line's is its start.
    pub end: Direction,
    /// mm/s as requested, before the machine's limits.
    pub rate: f64,
    /// An arc's radius, whose chords' junctions cap its speed; None for a line.
    pub radius: Option<f64>,
    /// mm/s: the most it may enter at besides its junction (a chord inside an arc); infinite for
    /// none.
    pub junction: f64,
    /// How many of the queue's blocks the firmware cuts it into.
    pub slots: f64,
    /// A probe's search: the touch stops the motors where it is, so it does not slow down at its
    /// end, and the block after it starts from rest.
    pub instant: bool,
    pub payload: T,
}

/// A block as the machine runs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedBlock<T> {
    pub trapezoid: Trapezoid,
    /// mm/s: the speed it is planned to cruise at.
    pub nominal: f64,
    pub payload: T,
}

/// A block in the planner's queue, with the fields Block.cpp plans it by.
#[derive(Debug, Clone, Copy)]
struct Block<T> {
    length: f64,
    nominal: f64,
    accel: f64,
    max_entry: f64,
    entry: f64,
    /// The exit speed its trapezoid was last calculated with (`exit_speed`).
    exit: f64,
    /// The peak speed of that trapezoid (`maximum_rate`).
    cruise: f64,
    recalculate: bool,
    nominal_length: bool,
    ticking: bool,
    instant: bool,
    slots: f64,
    payload: T,
}

/// The share of a move along an axis below which the axis does not count (Robot.cpp).
const AXIS_SHARE: f64 = 1e-5;
/// The cosine past which a junction goes straight on (-) or back (+), which the deviation does
/// not bound.
const STRAIGHT: f64 = 0.9999;
/// The most blocks one move is cut into that the queue keeps apart.
const MAX_SLOTS: f64 = 32.0;

/// Robot::append_milestone: how fast a move goes, no axis faster than its rate and the path no
/// faster than the machine's.
pub fn capped_rate(direction: Direction, rate: f64, limits: &MachineLimits) -> f64 {
    let mut speed = rate;
    for (share, axis_rate) in direction.iter().zip(limits.axis_rate) {
        let share = share.abs();
        if share > AXIS_SHARE {
            speed = speed.min(axis_rate / 60.0 / share);
        }
    }
    match limits.path_rate {
        Some(path_rate) => speed.min(path_rate / 60.0),
        None => speed,
    }
}

/// Robot::append_milestone: a move's acceleration, the machine's less where an axis with an
/// acceleration of its own would go faster than that, X then Y then Z.
pub fn capped_acceleration(direction: Direction, limits: &MachineLimits) -> f64 {
    let mut acceleration = limits.acceleration;
    for (share, own) in direction.iter().zip(limits.axis_acceleration) {
        let share = share.abs();
        if let Some(own) = own
            && share > AXIS_SHARE
            && share * acceleration > own
        {
            acceleration *= own / (share * acceleration);
        }
    }
    acceleration
}

/// Robot::append_arc: how long the firmware's chords of an arc of `radius` are,
/// `mm_per_arc_segment` or longer where `mm_max_arc_error` allows.
pub fn arc_chord(radius: f64, limits: &MachineLimits) -> f64 {
    let mut chord = limits.arc_segment;
    let error = limits.arc_error;
    if error > 0.0 && 2.0 * radius > error {
        chord = chord.max(2.0 * (error * (2.0 * radius - error)).sqrt());
    }
    if chord < 0.0001 { 0.5 } else { chord }
}

/// The junction deviation the junction into a move turns by: `z_junction_deviation` for one
/// along Z alone, when set.
pub fn junction_deviation(direction: Direction, limits: &MachineLimits) -> f64 {
    let along_z = direction[0].abs() <= AXIS_SHARE && direction[1].abs() <= AXIS_SHARE;
    match limits.z_junction_deviation {
        Some(deviation) if along_z => deviation,
        _ => limits.junction_deviation,
    }
}

/// Planner::append_block: the most a junction lets the machine turn at, from the cosine of the
/// angle between the two directions (1 for a reversal, -1 for straight on); infinite when the
/// deviation does not limit it.
fn deviation_speed(cosine: f64, acceleration: f64, deviation: f64) -> f64 {
    if cosine < -STRAIGHT {
        return f64::INFINITY;
    }
    let sin_half = (0.5 * (1.0 - cosine)).sqrt();
    (acceleration * deviation * sin_half / (1.0 - sin_half)).sqrt()
}

/// The most the firmware's chords of an arc of `radius` let it go, where each turns into the
/// next by the angle a chord spans; infinite where the junction deviation is off.
pub fn arc_junction(radius: f64, acceleration: f64, deviation: f64, limits: &MachineLimits) -> f64 {
    if deviation <= 0.0 || radius <= 0.0 {
        return f64::INFINITY;
    }
    let angle = arc_chord(radius, limits) / radius;
    deviation_speed(-angle.cos(), acceleration, deviation)
}

/// How many slots `blocks` of the firmware's take in the queue: one at least, and no more than it
/// keeps apart.
fn slots_of(blocks: f64) -> f64 {
    blocks.clamp(1.0, MAX_SLOTS)
}

/// How many blocks the firmware cuts a line into: lengths of `mm_per_line_segment`.
pub fn line_slots(length: f64, limits: &MachineLimits) -> f64 {
    match limits.line_segment > 0.0 {
        true => slots_of((length / limits.line_segment).ceil()),
        false => 1.0,
    }
}

/// How many of the firmware's chords of an arc of `radius` a part of it as long as `length` comes
/// to, a fraction of one for a part shorter than a chord.
pub fn chord_slots(length: f64, radius: f64, limits: &MachineLimits) -> f64 {
    (length / arc_chord(radius, limits)).min(MAX_SLOTS)
}

/// Planner::max_allowable_speed: how fast it may go to reach `target` over `distance` at
/// `acceleration`.
fn allowable_speed(acceleration: f64, target: f64, distance: f64) -> f64 {
    (target * target + 2.0 * acceleration * distance).sqrt()
}

/// A Smoothieware-style planner queue for blocks carrying `T`. Blocks are appended as the
/// firmware appends them, each planned with every block in the queue (Planner::append_block and
/// recalculate); `take` starts the oldest, whose speeds are then final. The queue counts slots
/// as the firmware's ring of `planner_queue_size` blocks would hold them: the block that runs and
/// the next take one each, and every later move takes the blocks it is cut into.
pub struct BlockPlanner<'a, T> {
    limits: &'a MachineLimits,
    /// The queue from `first`: the block the machine runs, when it runs one, then those it has
    /// not started.
    blocks: Vec<Block<T>>,
    first: usize,
    ticking: bool,
    /// The slots of the blocks not started.
    waiting_slots: f64,
    /// The direction the last block appended ends in (`previous_unit_vec`).
    previous: Direction,
}

impl<'a, T: Copy> BlockPlanner<'a, T> {
    pub fn new(limits: &'a MachineLimits) -> Self {
        Self { limits, blocks: Vec::new(), first: 0, ticking: false, waiting_slots: 0.0, previous: [0.0; 3] }
    }

    /// How many blocks are queued and not started.
    pub fn queued(&self) -> usize {
        self.blocks.len() - self.first - usize::from(self.ticking)
    }

    /// The queue's slots in use.
    fn slots(&self) -> f64 {
        let running = usize::from(self.ticking);
        if self.queued() == 0 {
            return running as f64;
        }
        let next = self.blocks.get(self.first + running).map_or(0.0, |block| block.slots);
        running as f64 + 1.0 + self.waiting_slots - next
    }

    pub fn full(&self) -> bool {
        self.slots() >= self.limits.queue_size as f64
    }

    /// Plans a move into the queue; false when the queue is full.
    pub fn append(&mut self, input: PlannerInput<T>) -> bool {
        if self.full() {
            return false;
        }
        let limits = self.limits;
        let PlannerInput { length, start, radius, .. } = input;
        let deviation = junction_deviation(start, limits);
        let (accel, nominal) = match radius {
            None => (capped_acceleration(start, limits), capped_rate(start, input.rate, limits)),
            Some(radius) => {
                // Somewhere along it an arc runs along X, and somewhere along Y.
                let across = start[0].hypot(start[1]);
                let along_x = [across, 0.0, start[2]];
                let along_y = [0.0, across, start[2]];
                let accel = capped_acceleration(along_x, limits).min(capped_acceleration(along_y, limits));
                let nominal = capped_rate(along_x, input.rate, limits)
                    .min(capped_rate(along_y, input.rate, limits))
                    .min(arc_junction(radius, accel, deviation, limits));
                (accel, nominal)
            }
        };

        // Planner::append_block: the junction from the block before, which a probe's touch ends.
        let minimum = limits.minimum_speed;
        let mut max_entry = minimum;
        let before = match self.blocks.len() > self.first {
            true => self.blocks.last(),
            false => None,
        };
        if let Some(before) = before
            && !before.instant
            && deviation > 0.0
            && before.nominal > 0.0
        {
            let [x, y, z] = self.previous;
            let cosine = -x * start[0] - y * start[1] - z * start[2];
            if cosine <= STRAIGHT {
                max_entry = before
                    .nominal
                    .min(nominal)
                    .min(input.junction)
                    .min(deviation_speed(cosine, accel, deviation));
            }
        }
        let allowable = allowable_speed(accel, minimum, length);
        self.blocks.push(Block {
            length,
            nominal,
            accel,
            max_entry,
            entry: max_entry.min(allowable),
            exit: 0.0,
            cruise: 0.0,
            recalculate: true,
            nominal_length: nominal <= allowable,
            ticking: false,
            instant: input.instant,
            slots: input.slots,
            payload: input.payload,
        });
        self.waiting_slots += input.slots;
        self.previous = input.end;
        self.recalculate();
        true
    }

    /// The oldest block not started, its speeds final, as the machine starts it; the block it ran
    /// before has ended. None when none is queued: the queue is then empty, and the next block
    /// appended starts from rest.
    pub fn take(&mut self) -> Option<PlannedBlock<T>> {
        if self.ticking {
            self.first += 1;
            self.ticking = false;
        }
        if self.first > 1024 && self.first * 2 > self.blocks.len() {
            self.blocks.drain(..self.first);
            self.first = 0;
        }
        if self.first >= self.blocks.len() {
            self.blocks.clear();
            self.first = 0;
            return None;
        }
        let block = self.blocks.get_mut(self.first)?;
        // Conveyor::get_next_block: a block that runs is no longer planned.
        block.ticking = true;
        block.recalculate = false;
        if block.instant {
            block.cruise = block.nominal.min(allowable_speed(block.accel, block.entry, block.length));
            block.exit = block.cruise;
        }
        let planned = PlannedBlock {
            trapezoid: Trapezoid {
                length: block.length,
                entry: block.entry,
                cruise: block.cruise,
                exit: block.exit,
                accel: block.accel,
            },
            nominal: block.nominal,
            payload: block.payload,
        };
        self.waiting_slots -= block.slots;
        self.ticking = true;
        Some(planned)
    }

    /// Planner::recalculate: back from the newest block, each as fast as it may enter and still
    /// slow down in time, until one that cannot enter faster than it does; then forwards, each no
    /// faster than the one before lets it, and each block's trapezoid from its entry and the
    /// next's. The newest ends at the minimum speed.
    fn recalculate(&mut self) {
        let minimum = self.limits.minimum_speed;
        let Some(head) = self.blocks.len().checked_sub(1) else { return };
        let first = self.first;
        let blocks = &mut self.blocks;
        let mut index = head;
        if head > first {
            let mut entry = minimum;
            while index != first && blocks[index].recalculate {
                entry = reverse_pass(&mut blocks[index], entry);
                index -= 1;
            }
            let mut exit = max_exit_speed(&blocks[index]);
            while index != head {
                let previous = index;
                index += 1;
                exit = forward_pass(&mut blocks[index], exit);
                let (from, to) = (blocks[previous].entry, blocks[index].entry);
                calculate_trapezoid(&mut blocks[previous], from, to);
            }
        }
        let entry = blocks[index].entry;
        calculate_trapezoid(&mut blocks[index], entry, minimum);
    }
}

/// Block::reverse_pass: as fast as it may enter and still reach `exit` by its end.
fn reverse_pass<T>(block: &mut Block<T>, exit: f64) -> f64 {
    if block.entry != block.max_entry {
        if !block.nominal_length && block.max_entry > exit {
            block.entry = allowable_speed(block.accel, exit, block.length).min(block.max_entry);
            return block.entry;
        }
        block.entry = block.max_entry;
    }
    block.entry
}

/// Block::forward_pass: no faster than the block before can leave at; returns how fast it can
/// leave.
fn forward_pass<T>(block: &mut Block<T>, previous_exit: f64) -> f64 {
    let exit = previous_exit.min(block.nominal).min(block.max_entry);
    if exit <= block.entry {
        block.entry = exit;
        block.recalculate = false;
    }
    max_exit_speed(block)
}

/// Block::max_exit_speed: a running block's planned exit; otherwise as fast as it can reach.
fn max_exit_speed<T>(block: &Block<T>) -> f64 {
    if block.ticking {
        return block.exit;
    }
    if block.nominal_length {
        return block.nominal;
    }
    allowable_speed(block.accel, block.entry, block.length).min(block.nominal)
}

/// Block::calculate_trapezoid: the peak a block reaches between its entry and exit; a running
/// block keeps its own.
fn calculate_trapezoid<T>(block: &mut Block<T>, entry: f64, exit: f64) {
    if block.ticking {
        return;
    }
    block.exit = exit;
    let peak = (block.accel * block.length + (entry * entry + exit * exit) / 2.0).sqrt();
    block.cruise = entry.max(exit).max(block.nominal.min(peak));
}
