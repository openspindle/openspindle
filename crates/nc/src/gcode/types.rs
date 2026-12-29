//! The preview's data: a program's moves and what a machine's firmware does for a block.

use serde::{Deserialize, Serialize};

use crate::block::NcBlockProblem;

/// X, Y and Z.
pub type Point3 = [f64; 3];

/// The tools a machine's firmware reports (`T:`): the one it takes to be in the spindle, -1 for
/// none, and the one a tool change asks for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolStatus {
    pub tool: f64,
    pub target: f64,
}

/// Whose default rate a move moves at, where the program set none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DefaultRate {
    Seek,
    Feed,
}

/// What the machine waits for the user for after a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wait {
    /// A tool change, at the position it waits at.
    Tool,
}

/// A move of the preview, from where the tool was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GCodeSegment {
    pub start: Point3,
    pub end: Point3,
    pub rapid: bool,
    /// Rate in mm/min: the last F, else 3000 for a rapid and 600 for a feed move, or as a
    /// firmware keeps its rates (`GCodeFirmware::rates`), times a program's override (M220),
    /// which probing moves do not take.
    pub feed: f64,
    /// One-based source line, including blank lines and comments.
    pub line: usize,
    pub tool: f64,
    pub spindle: f64,
    /// A probing move: it ends where the probe, or a tool on a tool setter, touches.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub probing: bool,
    /// The sample of a probe grid the move belongs to, from 0 in the order they are probed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_point: Option<usize>,
    /// A move of a routine the machine's firmware runs for its block (`GCodeFirmware::run`): a
    /// tool change's, probing's or the firmware's automation's, rather than the block's own
    /// move, which a firmware may only place in machine coordinates (G53).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routine: bool,
    /// A chord of an arc (G2, G3), which the preview draws the arc with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub arc: bool,
    /// A G53 block's own move, which the firmware places in machine coordinates.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub machine: bool,
    /// Whose default rate it moves at, where the program set none: its firmware's seek rate or
    /// feed (`GCodeFirmware::rates`), which a machine's configuration may set otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_rate: Option<DefaultRate>,
    /// The tools its firmware reports while it moves (`ToolStatus`), from the firmware's status
    /// (`GCodeFirmware::initial_status`). Absent, the tool reported is the move's own and the
    /// one asked for unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_tool: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_target: Option<f64>,
    /// The machine waits for the user after it: for a tool change, at the position it waits at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<Wait>,
    /// For a routine's move made in work coordinates the routine set itself (a 3D probe's
    /// descent and searches beside the stock after it touched the top), the work offset it is
    /// made in (`FirmwareMove::work_offset`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_offset: Option<Point3>,
}

/// A move a machine's firmware makes for a block, in the program's work coordinates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareMove {
    pub end: Point3,
    pub rapid: bool,
    /// mm/min, for timing. Absent, it moves at the rate in effect: a rapid at the seek rate,
    /// times `seek_scale`, and any other move at the feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<f64>,
    /// For a rapid without a feed, its share of the seek rate, as an override sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub probing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_point: Option<usize>,
    /// The tool in the spindle; the active tool when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<f64>,
    /// What the firmware reports while it moves; its status before the block when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ToolStatus>,
    /// The machine waits for the user after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<Wait>,
    /// The work offset it is made in, for a move the firmware makes in work coordinates its
    /// routine set during the block (a touch of the stock's top sets work Z, which the probe
    /// then goes below by a distance): the machine reports where such a move takes the tool
    /// from where the touch was, not from the setup's model. Absent, it is placed by machine
    /// position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_offset: Option<Point3>,
}

/// What a machine's firmware does for a block: its moves, and what it leaves set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareEffect {
    pub moves: Vec<FirmwareMove>,
    /// The work offset afterwards, shifting absolute targets as G92 does (G10 L20 sets it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Point3>,
    /// Whether it sets work Z, as a touch of the stock's top does, even to the Z it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sets_work_z: bool,
    /// The tool in the spindle afterwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<f64>,
    /// The feed afterwards, in mm/min: the firmware reads a claimed block's F its own way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<f64>,
    /// What the firmware reports afterwards (`ToolStatus`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ToolStatus>,
}

/// A block's words but its G and M codes: the last of each letter, in program units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BlockWords {
    values: [Option<f64>; 26],
}

impl BlockWords {
    fn slot(letter: char) -> Option<usize> {
        letter.is_ascii_uppercase().then(|| letter as usize - 'A' as usize)
    }

    /// The value of the word `letter` (upper case), as the `words.get(letter)`.
    pub fn get(&self, letter: char) -> Option<f64> {
        Self::slot(letter).and_then(|slot| self.values[slot])
    }

    /// Whether the block has the word `letter`.
    pub fn has(&self, letter: char) -> bool {
        self.get(letter).is_some()
    }

    /// Sets the word `letter`, replacing an earlier one.
    pub fn set(&mut self, letter: char, value: f64) {
        if let Some(slot) = Self::slot(letter) {
            self.values[slot] = Some(value);
        }
    }

    /// The letters it has, in alphabetical order.
    pub fn letters(&self) -> impl Iterator<Item = char> + '_ {
        ('A'..='Z').filter(|letter| self.has(*letter))
    }

    pub(super) fn clear(&mut self) {
        self.values = [None; 26];
    }
}

/// A block as a machine's firmware reads it, with the preview's state before it.
#[derive(Debug, Clone, Copy)]
pub struct FirmwareBlock<'a> {
    pub line: usize,
    /// The line as written, for what its numbers cannot tell: a firmware that reads a code's
    /// decimals as a whole subcode tells M480.10 from M480.1.
    pub text: &'a str,
    pub g_codes: &'a [f64],
    pub m_codes: &'a [f64],
    /// Its other words, the last of each letter, in program units.
    pub words: &'a BlockWords,
    /// Where the tool is, in the program's work coordinates.
    pub position: Point3,
    /// Millimetres per program unit.
    pub scale: f64,
    pub absolute: bool,
    pub offset: Point3,
    /// The motion mode (G0 to G3) the block moves in; None when none is active.
    pub motion: Option<u8>,
    /// mm/min, as F last set it; None before any.
    pub feed: Option<f64>,
    /// The tool in the spindle, and the one T last selected.
    pub tool: f64,
    pub selected_tool: f64,
}

/// A firmware's rates, mm/min, where it keeps G0's apart from the feed as Smoothieware does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FirmwareRates {
    /// G0's, which an F read in G0 mode sets instead of the feed.
    pub seek: f64,
    /// Any other move's before any F.
    pub feed: f64,
}

/// A machine's firmware, as far as the preview follows how it moves: the codes it reads its own
/// way or runs routines for (machine coordinates, probing, tool changes). Without one the
/// preview omits them, as it cannot tell where they go. One value serves one parse: `run` may
/// keep what earlier blocks did.
pub trait GCodeFirmware {
    /// Whether it reads a G or M code (`letter` 'G' or 'M'; a subcode as its decimals) itself.
    fn handles(&self, letter: char, code: f64) -> bool;
    /// What a block with one of its codes does; None when the preview cannot follow it.
    fn run(&mut self, block: &FirmwareBlock<'_>) -> Option<FirmwareEffect>;
    /// Its rates where it keeps G0's apart from the feed. Moves at either until the program sets
    /// it are marked so (`GCodeSegment::default_rate`).
    fn rates(&self) -> Option<FirmwareRates> {
        None
    }
    /// What it reports at the program's start (`ToolStatus`), which its blocks change
    /// (`FirmwareEffect::status`); None, the preview leaves what it reports out.
    fn initial_status(&self) -> Option<ToolStatus> {
        None
    }
    /// Where the tool's tip is as the program starts, in its work coordinates, such as where the
    /// machine was at Run; None, at the work origin.
    fn initial_position(&self) -> Option<Point3> {
        None
    }
}

/// The lines a program holds that cannot run as written: the first, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UnreadableLines {
    pub line: usize,
    pub problem: NcBlockProblem,
    pub count: usize,
}

/// A work offset a program sets, from a segment on (`GCodeProgram::offsets`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramOffset {
    /// The first segment it applies to: the next one after the block that set it.
    pub segment: usize,
    pub offset: Point3,
    /// Its block set work Z, even to the Z it was (`FirmwareEffect::sets_work_z`, G92 Z).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sets_work_z: bool,
}

/// The box a program's segments span, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GCodeBounds {
    pub min: Point3,
    pub max: Point3,
    pub size: Point3,
}

/// A program as the preview reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GCodeProgram {
    pub name: String,
    pub source: String,
    pub lines: Vec<String>,
    pub line_count: usize,
    pub segments: Vec<GCodeSegment>,
    pub bounds: GCodeBounds,
    /// Ascending.
    pub tools: Vec<f64>,
    /// Lines the preview leaves out as they cannot run as written; None when every line can.
    pub unreadable: Option<UnreadableLines>,
    /// The work offsets in effect, as G92 and a firmware's blocks set them
    /// (`FirmwareEffect::offset`), in segment order: one from the first segment, [0, 0, 0]
    /// unless a block before it sets another, then one for each change and for each block that
    /// sets work Z. A segment's points less its offset are where they are in the machine's work
    /// coordinates.
    pub offsets: Vec<ProgramOffset>,
}
