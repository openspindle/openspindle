//! The job preview's clock: plays a setup's moves at the times its machine's planner takes for
//! them (`MoveTiming`), or at a nominal pace where the plan has none. It only animates the
//! viewers; nothing in it touches the machine.

use std::sync::Arc;
use std::time::Instant;

use openspindle_ports::{MoveKind, MoveTiming, PlanKey, SetupId, TimingBasis, ToolpathData};

/// Feed, arc and probe moves in the nominal pace, mm/s.
const NOMINAL_FEED: f32 = 25.0;
/// Rapids in the nominal pace, mm/s.
const NOMINAL_RAPID: f32 = 100.0;
/// The playback speeds accepted.
pub const SPEED_MIN: f32 = 0.1;
pub const SPEED_MAX: f32 = 100.0;

/// When each move of a plan starts, seconds from the program's start.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanTiming {
    /// One per move, rising.
    pub start_s: Arc<[f32]>,
    /// How long each move takes, one per move; until the next starts the machine stands still.
    pub duration_s: Arc<[f32]>,
    pub total_s: f32,
    /// What the times are estimated from; None for the nominal pace (`nominal_timing`).
    pub basis: Option<TimingBasis>,
    /// How long each of the plan's operations takes, by its index into the plan's operations;
    /// empty when the plan does not say which operation each move is of.
    pub operation_s: Arc<[f32]>,
}

impl PlanTiming {
    /// The move under way at `time` and how far along it the tool is (0–1).
    pub fn at(&self, time: f32) -> Option<(u32, f32)> {
        let count = self.start_s.len();
        if count == 0 {
            return None;
        }
        let time = time.clamp(0.0, self.total_s);
        // The last move starting at or before `time`.
        let index = self.start_s.partition_point(|&start| start <= time).saturating_sub(1);
        let start = self.start_s.get(index).copied().unwrap_or(0.0);
        let next = self.start_s.get(index + 1).copied().unwrap_or(self.total_s);
        // A dwell after the move shows it made.
        let length =
            self.duration_s.get(index).copied().map_or(next - start, |duration| duration.min(next - start));
        let fraction = if length > 0.0 { ((time - start) / length).clamp(0.0, 1.0) } else { 1.0 };
        Some((u32::try_from(index).unwrap_or(u32::MAX), fraction))
    }

    /// When move `index` starts; the end for an index past the last move.
    pub fn start_of(&self, index: u32) -> f32 {
        self.start_s.get(index as usize).copied().unwrap_or(self.total_s)
    }
}

/// The nominal pace a preview plays at where its plan has no timing of its machine's: feeds,
/// arcs and probing at 25 mm/s, rapids at 100 mm/s.
pub fn nominal_timing(data: &ToolpathData) -> PlanTiming {
    let mut start_s = Vec::with_capacity(data.len());
    let mut duration_s = Vec::with_capacity(data.len());
    let by_operation = data.operation.len() == data.len();
    let mut operation_s = vec![0.0f32; if by_operation { data.operations.len() } else { 0 }];
    let mut time = 0.0f32;
    for i in 0..data.len() {
        start_s.push(time);
        duration_s.push(0.0);
        let (Some(from), Some(to), Some(kind)) = (data.from.get(i), data.to.get(i), data.kind.get(i)) else {
            continue;
        };
        let length =
            ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2) + (to[2] - from[2]).powi(2)).sqrt();
        let speed = match kind {
            MoveKind::Rapid => NOMINAL_RAPID,
            MoveKind::Feed | MoveKind::Arc | MoveKind::Probe => NOMINAL_FEED,
        };
        if length.is_finite() {
            let seconds = length / speed;
            time += seconds;
            if let Some(duration) = duration_s.last_mut() {
                *duration = seconds;
            }
            if let Some(of) = data.operation.get(i).and_then(|&at| operation_s.get_mut(usize::from(at))) {
                *of += seconds;
            }
        }
    }
    PlanTiming {
        start_s: start_s.into(),
        duration_s: duration_s.into(),
        total_s: time,
        basis: None,
        operation_s: operation_s.into(),
    }
}

/// A plan's timing by its machine's planner, with each operation's share: its moves and the
/// machine standing still before each (a spindle starting, a dwell). None when it does not time
/// every move of `data`.
pub fn machine_timing(data: &ToolpathData, timing: &MoveTiming) -> Option<PlanTiming> {
    if timing.start_s.len() != data.len() || timing.duration_s.len() != data.len() {
        return None;
    }
    let by_operation = data.operation.len() == data.len();
    let mut operation_s = vec![0.0f32; if by_operation { data.operations.len() } else { 0 }];
    let mut ended = 0.0f32;
    for (i, (&start, &duration)) in timing.start_s.iter().zip(timing.duration_s.iter()).enumerate() {
        let standing = (start - ended).max(0.0);
        ended = start + duration;
        if let Some(of) = data.operation.get(i).and_then(|&at| operation_s.get_mut(usize::from(at))) {
            *of += standing + duration;
        }
    }
    Some(PlanTiming {
        start_s: Arc::clone(&timing.start_s),
        duration_s: Arc::clone(&timing.duration_s),
        total_s: timing.total_s,
        basis: Some(timing.basis),
        operation_s: operation_s.into(),
    })
}

/// Where the preview is: what present turns into the viewer's playback overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaybackFrame {
    /// The move under way.
    pub move_index: u32,
    /// How far along it the tool is, 0–1.
    pub fraction: f32,
    /// Moves `[0, revealed)` are made.
    pub revealed: u32,
    /// Seconds from the program's start.
    pub time_s: f32,
    /// The 1-based program line of the move under way.
    pub line: u32,
}

/// The preview clock of the selected setup's plan.
#[derive(Clone, Debug)]
pub struct JobPlayback {
    /// The setup and plan it plays; a new plan key resets it.
    pub setup: Option<SetupId>,
    pub key: Option<PlanKey>,
    pub playing: bool,
    /// How many times faster than the plan's times it plays.
    pub speed: f32,
    pub time_s: f32,
    pub total_s: f32,
    /// None until it is played or sought: the viewers show the whole program.
    pub frame: Option<PlaybackFrame>,
    /// The program line a seek by line showed (0 for the start): the frame's line until playback
    /// moves on, so a line without moves stays the one on show.
    pub held_line: Option<u32>,
    /// When it last started playing, and its time then.
    anchor: Option<(Instant, f32)>,
}

impl Default for JobPlayback {
    fn default() -> Self {
        Self {
            setup: None,
            key: None,
            playing: false,
            speed: 1.0,
            time_s: 0.0,
            total_s: 0.0,
            frame: None,
            held_line: None,
            anchor: None,
        }
    }
}

impl JobPlayback {
    /// Whether it is at the end of its plan.
    pub fn at_end(&self) -> bool {
        self.total_s > 0.0 && self.time_s >= self.total_s
    }

    /// The share of the plan played, 0–1.
    pub fn progress(&self) -> f32 {
        if self.total_s > 0.0 { (self.time_s / self.total_s).clamp(0.0, 1.0) } else { 0.0 }
    }

    /// Forgets where it was and plays `setup`'s plan `key` next.
    pub(crate) fn reset(&mut self, plate: Option<SetupId>, key: Option<PlanKey>) {
        let speed = self.speed;
        *self = Self { setup: plate, key, speed, ..Self::default() };
    }

    pub(crate) fn set_total(&mut self, total_s: f32) {
        self.total_s = total_s;
    }

    pub(crate) fn play(&mut self, now: Instant) {
        if self.at_end() {
            self.time_s = 0.0;
        }
        self.playing = true;
        self.held_line = None;
        self.anchor = Some((now, self.time_s));
    }

    pub(crate) fn pause(&mut self, now: Instant) {
        self.advance_to(now);
        self.playing = false;
        self.anchor = None;
    }

    pub(crate) fn seek(&mut self, time_s: f32, now: Instant) {
        self.time_s = time_s.clamp(0.0, self.total_s.max(0.0));
        self.held_line = None;
        if self.playing {
            self.anchor = Some((now, self.time_s));
        }
    }

    /// Shows 1-based `line` made: the time where the first move after it starts, on `timing`
    /// with the lines of `data`, and the line held on show.
    pub(crate) fn seek_line(&mut self, line: u32, timing: &PlanTiming, data: &ToolpathData, now: Instant) {
        let after = data.line.partition_point(|&l| l <= line);
        self.seek(timing.start_of(u32::try_from(after).unwrap_or(u32::MAX)), now);
        self.held_line = Some(line);
    }

    pub(crate) fn set_speed(&mut self, speed: f32, now: Instant) {
        if self.playing {
            self.advance_to(now);
            self.anchor = Some((now, self.time_s));
        }
        self.speed = if speed.is_finite() { speed.clamp(SPEED_MIN, SPEED_MAX) } else { 1.0 };
    }

    /// Moves the time on to `now` while playing; stops at the end.
    pub(crate) fn advance_to(&mut self, now: Instant) {
        if let (true, Some((since, from))) = (self.playing, self.anchor) {
            let elapsed = now.saturating_duration_since(since).as_secs_f32() * self.speed;
            self.time_s = (from + elapsed).min(self.total_s);
            if self.time_s >= self.total_s {
                self.playing = false;
                self.anchor = None;
            }
        }
    }

    /// The frame at its time on `timing`, with the lines of `data`.
    pub(crate) fn update_frame(&mut self, timing: &PlanTiming, data: &ToolpathData) {
        let count = u32::try_from(timing.start_s.len()).unwrap_or(u32::MAX);
        let ended = self.at_end();
        self.frame = timing.at(self.time_s).map(|(move_index, fraction)| PlaybackFrame {
            move_index,
            fraction,
            // At the end every move is made, the last one too.
            revealed: if ended { count } else { move_index },
            time_s: self.time_s,
            line: match self.held_line {
                Some(line) => line,
                None => data.line.get(move_index as usize).copied().unwrap_or(0),
            },
        });
    }
}
