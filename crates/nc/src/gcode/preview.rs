//! The preview's state while it reads a program.

use std::collections::HashSet;

use crate::block::NcBlock;
use crate::codes::{
    ABSOLUTE, ABSOLUTE_CENTRES, CANCEL_CYCLE, INCHES, MILLIMETRES, PLANE_CODES, RELATIVE, RELATIVE_CENTRES,
    is_motion,
};

use super::arc::length;
use super::source::{DEFAULT_FEED, EPSILON, MAX_SEGMENTS, RAPID_FEED};
use super::types::{
    DefaultRate, FirmwareMove, FirmwareRates, GCodeSegment, Point3, ProgramOffset, ToolStatus,
};

/// What kind of move a segment is, beyond a programmed straight move.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Routine,
    Machine,
    Arc,
}

/// The tools the preview's moves use, as a set of numbers (`-0` and `0` alike).
#[derive(Default)]
pub(super) struct Tools {
    pub(super) seen: HashSet<u64>,
    pub(super) list: Vec<f64>,
}

impl Tools {
    pub(super) fn add(&mut self, tool: f64) {
        let tool = tool + 0.0;
        if self.seen.insert(tool.to_bits()) {
            self.list.push(tool);
        }
    }
}

/// The preview's state while it reads a program.
pub(super) struct Preview {
    pub(super) segments: Vec<GCodeSegment>,
    pub(super) tools: Tools,
    pub(super) position: Point3,
    pub(super) offset: Point3,
    pub(super) offsets: Vec<ProgramOffset>,
    pub(super) rates: Option<FirmwareRates>,
    /// G0's rate, where the firmware keeps it apart from the feed.
    pub(super) seek: Option<f64>,
    /// Whether the program set G0's rate, which is the firmware's own until it does.
    pub(super) seek_set: bool,
    pub(super) feed: Option<f64>,
    pub(super) feed_override: f64,
    pub(super) tool: f64,
    pub(super) spindle: f64,
    pub(super) spindle_running: bool,
    /// What the firmware reports, where the preview follows it.
    pub(super) status: Option<ToolStatus>,
    /// Whether a move found the preview's segments full, which ends it.
    pub(super) segment_limit: bool,
}

impl Preview {
    /// A programmed move, or a firmware's with its own feed, tool and status, and what kind: a
    /// routine's, a G53 block's own or an arc's chord. A move too short to draw passes a wait it
    /// carries on to the move before it.
    pub(super) fn append(
        &mut self,
        end: Point3,
        rapid: bool,
        line: usize,
        made: Option<&FirmwareMove>,
        kind: Option<Kind>,
    ) {
        if self.segments.len() >= MAX_SEGMENTS {
            self.segment_limit = true;
            return;
        }
        if length(&self.position, &end) < EPSILON {
            self.position = end;
            if let Some(wait) = made.and_then(|made| made.wait)
                && let Some(before) = self.segments.last_mut()
            {
                before.wait = Some(wait);
            }
            return;
        }
        let mut default_rate = None;
        let nominal_feed = if let Some(feed) = made.and_then(|made| made.feed) {
            feed
        } else if rapid {
            if self.rates.is_some() && !self.seek_set {
                default_rate = Some(DefaultRate::Seek);
            }
            self.seek.or(self.feed).unwrap_or(RAPID_FEED)
                * made.and_then(|made| made.seek_scale).unwrap_or(1.0)
        } else {
            if self.rates.is_some() && self.feed.is_none() {
                default_rate = Some(DefaultRate::Feed);
            }
            self.feed.or(self.rates.map(|rates| rates.feed)).unwrap_or(DEFAULT_FEED)
        };
        let probing = made.is_some_and(|made| made.probing);
        let moved_by = made.and_then(|made| made.tool).unwrap_or(self.tool);
        let reported = made.and_then(|made| made.status).or(self.status);
        self.segments.push(GCodeSegment {
            start: self.position,
            end,
            rapid,
            // A probe searches at its own feed, whatever the override.
            feed: if probing { nominal_feed } else { nominal_feed * self.feed_override },
            line,
            tool: moved_by,
            spindle: if self.spindle_running { self.spindle } else { 0.0 },
            probing,
            probe_point: made.and_then(|made| made.probe_point),
            routine: kind == Some(Kind::Routine),
            machine: kind == Some(Kind::Machine),
            arc: kind == Some(Kind::Arc),
            default_rate,
            status_tool: reported.map(|status| status.tool),
            status_target: reported.map(|status| status.target),
            wait: made.and_then(|made| made.wait),
            work_offset: made.and_then(|made| made.work_offset),
        });
        self.tools.add(moved_by);
        self.position = end;
    }

    /// The work offset from the next segment on, and whether its block set work Z.
    pub(super) fn set_offset(&mut self, next: Point3, sets_work_z: bool) {
        let changed = next.iter().zip(self.offset).any(|(value, offset)| *value != offset);
        self.offset = next;
        if !changed && !sets_work_z {
            return;
        }
        let segment = self.segments.len();
        let last = self.offsets.last().copied();
        let replaces = last.is_some_and(|last| last.segment == segment);
        let entry = ProgramOffset {
            segment,
            offset: next,
            sets_work_z: sets_work_z || (replaces && last.is_some_and(|last| last.sets_work_z)),
        };
        match self.offsets.last_mut() {
            Some(last) if replaces => *last = entry,
            _ => self.offsets.push(entry),
        }
    }
}

/// Words the preview follows; any other leaves its block out.
pub(super) const KNOWN_WORDS: [char; 16] =
    ['X', 'Y', 'Z', 'I', 'J', 'K', 'R', 'F', 'S', 'T', 'N', 'O', 'P', 'L', 'H', 'D'];
/// The work coordinate system the preview is in, path control (how corners blend, not the
/// programmed path), cancelled compensation and feed modes change no path drawn.
pub(super) const PATHLESS_G_CODES: [f64; 9] = [54.0, 61.0, 61.1, 64.0, 40.0, 49.0, 93.0, 94.0, 95.0];

/// Whether the preview follows a G code the interpreter reads: a mode it draws by, or one that
/// changes no path drawn.
pub(super) fn follows(code: f64) -> bool {
    is_motion(code)
        || PLANE_CODES.contains(&code)
        || [INCHES, MILLIMETRES, ABSOLUTE, RELATIVE, ABSOLUTE_CENTRES, RELATIVE_CENTRES, CANCEL_CYCLE]
            .contains(&code)
        || PATHLESS_G_CODES.contains(&code)
}

/// A block without the G and M codes a machine's firmware reads its own way.
pub(super) fn unclaimed(block: &NcBlock, claims: impl Fn(char, f64) -> bool) -> NcBlock {
    let words = block
        .words
        .iter()
        .filter(|word| !matches!(word.letter, 'G' | 'M') || !claims(word.letter, word.value))
        .copied()
        .collect();
    NcBlock { words, ..block.clone() }
}
