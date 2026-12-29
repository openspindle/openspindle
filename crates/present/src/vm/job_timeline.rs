//! The job timeline's view models (P26): the bar under the Job view, scrubbing the program by its
//! steps (its lines that run), playing the preview, or following this window's job.

use std::sync::Arc;

use openspindle_app::{Command, PlaybackCmd};

use super::{ActionVm, HeaderVm, SelectFieldVm};
use crate::vm::Availability;

/// The timeline under the 3D view.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineVm {
    /// "Toolpath Preview · 1:58 + 1 tool change", "Live Position · 2:50 left", "End of Job", its
    /// tooltip what the time is estimated from while it shows one; the position after it ("Line
    /// 27", "Line 12 · Probe point 3", "Start"); "Back to Live" / "Back to Job Position" at its
    /// end once the user scrubbed away from the job.
    pub header: HeaderVm,
    /// "Playback": the playback speeds ("1×"), each choosing itself.
    pub speed: SelectFieldVm,
    /// "Go to Program Start".
    pub start: ActionVm,
    /// "Play Preview" / "Pause Preview".
    pub toggle: ActionVm,
    pub playing: bool,
    /// "Go to Program End".
    pub end: ActionVm,
    pub scrubber: ScrubberVm,
    /// "42%".
    pub percent: String,
}

/// The slider over the program's steps, with its ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrubberVm {
    /// The step on show, 0 (before the first) to `count`.
    pub cursor: u32,
    /// Whether seeking is allowed now; its reason as the tooltip when not.
    pub availability: Availability,
    pub steps: Arc<Steps>,
}

impl ScrubberVm {
    /// The number of steps.
    pub fn count(&self) -> u32 {
        u32::try_from(self.steps.lines.len()).unwrap_or(u32::MAX)
    }

    /// What going to `step` emits: showing its line made (the start for step 0).
    pub fn seek(&self, step: u32) -> Command {
        let line = match step {
            0 => 0,
            step => self.steps.lines.get(step as usize - 1).copied().unwrap_or(0),
        };
        Command::Playback(PlaybackCmd::SeekLine(line))
    }
}

/// A program's steps and the marks on them, made once per program.
#[derive(Debug, Default, PartialEq)]
pub struct Steps {
    /// The 1-based program line of each step, rising.
    pub lines: Vec<u32>,
    pub ticks: Vec<TickVm>,
}

impl Steps {
    /// The step that shows `line`: the first step on or after it, 0 for none.
    pub fn step_for_line(&self, line: u32) -> u32 {
        if line == 0 {
            return 0;
        }
        let at = self.lines.partition_point(|&l| l < line);
        let count = self.lines.len();
        u32::try_from((at + 1).min(count)).unwrap_or(u32::MAX)
    }
}

/// A mark under the slider: where an operation, a section, a pause, a spindle change or the end
/// starts.
#[derive(Clone, Debug, PartialEq)]
pub struct TickVm {
    pub step: u32,
    pub line: u32,
    /// An operation's start (outlined) rather than an event (filled).
    pub operation: bool,
    /// "Face3 · Line 36".
    pub title: String,
}
