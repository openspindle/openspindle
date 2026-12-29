//! The parts of a program's toolpath, which an operation can leave out one by one

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use super::operation::{Operation, OperationSource};
use crate::compile::cutting_bounds::cuts;
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::gcode::{GCodeProgram, GCodeSegment, parse_gcode};
use openspindle_nc::numbers::{fixed, parse_number};
use openspindle_nc::numbers::{nan_max, nan_min};

/// A position in program X and Y.
pub type PartPoint = [f64; 2];

/// One part of a program's toolpath, as pcb2gcode writes one per mask opening, hole or
/// isolation loop: the rapid that brings the tool over it, then its cuts, up to the retract after
/// them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolpathPart {
    /// Its place in the program, from 0.
    pub index: usize,
    /// Inclusive one-based lines: its approach, if a rapid in X or Y brings the tool there,
    /// through its last cut.
    pub start_line: usize,
    pub end_line: usize,
    /// The X and Y bounds of its cuts, in program coordinates.
    pub min: PartPoint,
    pub max: PartPoint,
    /// The middle of its bounds: where it is, which suppressing it keeps (`suppressed_parts`).
    pub center: PartPoint,
    /// Where its first cut starts: where its approach brings the tool.
    pub start: PartPoint,
    /// The X and Y of its cuts' ends, two points (four numbers) per cut, in program coordinates.
    pub cuts: Vec<f32>,
}

/// How far a suppressed part's kept middle may lie from a part of a toolpath generated again, mm.
pub const PART_MATCH_TOLERANCE: f64 = 0.5;

fn travels_xy(segment: &GCodeSegment) -> bool {
    segment.start[0] != segment.end[0] || segment.start[1] != segment.end[1]
}

/// A run of cuts being read.
struct Run {
    start_line: usize,
    end_line: usize,
    start: PartPoint,
    min: [f64; 3],
    max: [f64; 3],
    ends: Vec<f32>,
}

/// A program's parts, in program order: each run of cuts between two rapids that reaches below
/// Z0. Lines between a part's approach and its last cut (feed words, dwells) are its own; its
/// retract and what follows are not, so leaving a part out leaves the tool where the part before
/// it retracted to. Cuts are as a machine of `numbers` makes them (`cuts`).
pub fn toolpath_parts(program: &GCodeProgram, numbers: &ToolNumbers) -> Vec<ToolpathPart> {
    let mut parts: Vec<ToolpathPart> = Vec::new();
    let mut approach: Option<usize> = None;
    let mut run: Option<Run> = None;
    let close = |run: Option<Run>, parts: &mut Vec<ToolpathPart>| {
        let Some(run) = run else { return };
        if run.min[2] >= 0.0 {
            return;
        }
        let Run { start_line, end_line, start, min, max, ends } = run;
        parts.push(ToolpathPart {
            index: parts.len(),
            start_line,
            end_line,
            min: [min[0], min[1]],
            max: [max[0], max[1]],
            center: [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0],
            start,
            cuts: ends,
        });
    };
    for segment in &program.segments {
        if !cuts(numbers, segment) {
            close(run.take(), &mut parts);
            // Only travel in X or Y brings the tool over a part; a retract does not.
            if segment.rapid {
                approach = travels_xy(segment).then_some(segment.line);
            }
            continue;
        }
        let current = run.get_or_insert_with(|| Run {
            start_line: approach.unwrap_or(segment.line),
            end_line: segment.line,
            start: [segment.start[0], segment.start[1]],
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
            ends: Vec::new(),
        });
        current.end_line = segment.line;
        current.ends.extend(
            [segment.start[0], segment.start[1], segment.end[0], segment.end[1]].map(|value| value as f32),
        );
        for point in [segment.start, segment.end] {
            for ((min, max), value) in current.min.iter_mut().zip(current.max.iter_mut()).zip(point) {
                *min = nan_min(*min, value);
                *max = nan_max(*max, value);
            }
        }
    }
    close(run, &mut parts);
    parts
}

/// Inclusive ranges of an operation's own lines.
type LineRanges = Arc<Vec<(usize, usize)>>;

/// A kept NC's parts, and the lines one set of suppressed points leaves out of it.
struct Cached {
    /// The tool numbers of the machine it was read for.
    numbers: ToolNumbers,
    /// Where the NC text was, its length and a sample of it: what finds it again quickly.
    address: usize,
    length: usize,
    sample: u64,
    /// The whole text's hash: what finds a copy of it.
    digest: u64,
    parts: Arc<Vec<ToolpathPart>>,
    /// The suppressed points it last matched, and the ranges they leave out.
    left_out: Option<(Vec<PartPoint>, LineRanges)>,
}

/// The NC texts parsed last, newest first. (The keeps parts per source object; an NC text
/// here is found again by where it is and a sample of it, else by its whole text.)
static PARTS: LazyLock<Mutex<Vec<Cached>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// How many NC texts `PARTS` keeps.
const CACHED_TEXTS: usize = 8;

/// A hash of up to 64 windows of 64 bytes spread over the text, and its length.
fn sample_of(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut hasher = DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    let step = (bytes.len() / 64).max(1);
    let mut at = 0;
    while at < bytes.len() {
        bytes.get(at..(at + 64).min(bytes.len())).hash(&mut hasher);
        at += step;
    }
    bytes.get(bytes.len().saturating_sub(64)..).hash(&mut hasher);
    hasher.finish()
}

fn digest_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The cache entry of a text, found or made, moved to the front; `None` where the cache cannot
/// be used.
fn with_cached<T>(
    numbers: &ToolNumbers,
    nc: &str,
    name: &str,
    read: impl FnOnce(&mut Cached) -> T,
) -> Option<T> {
    let mut cache = PARTS.lock().ok()?;
    let (address, length, sample) = (nc.as_ptr() as usize, nc.len(), sample_of(nc));
    let mut found = cache.iter().position(|entry| {
        entry.numbers == *numbers
            && entry.address == address
            && entry.length == length
            && entry.sample == sample
    });
    if found.is_none() {
        let digest = digest_of(nc);
        found = cache
            .iter()
            .position(|entry| entry.numbers == *numbers && entry.length == length && entry.digest == digest);
        match found {
            Some(at) => {
                if let Some(entry) = cache.get_mut(at) {
                    entry.address = address;
                    entry.sample = sample;
                }
            }
            None => {
                let parts = Arc::new(toolpath_parts(&parse_gcode(nc, Some(name), None), numbers));
                let numbers = numbers.clone();
                cache.insert(0, Cached { numbers, address, length, sample, digest, parts, left_out: None });
                cache.truncate(CACHED_TEXTS);
                found = Some(0);
            }
        }
    }
    let at = found?;
    if at > 0 {
        let entry = cache.remove(at);
        cache.insert(0, entry);
    }
    cache.first_mut().map(read)
}

/// The NC an operation's parts are of: a PCB operation's generated program.
fn parted_nc(operation: &Operation) -> Option<&str> {
    match &operation.source {
        OperationSource::Pcb(source) => source.nc.as_deref(),
        _ => None,
    }
}

/// The parts of an operation's toolpath, which can be suppressed one by one: a PCB operation's,
/// from its generated program, on a machine of `numbers`; None for another operation or one still
/// to generate.
pub fn operation_parts(operation: &Operation, numbers: &ToolNumbers) -> Option<Arc<Vec<ToolpathPart>>> {
    let nc = parted_nc(operation)?;
    with_cached(numbers, nc, &operation.name, |entry| entry.parts.clone())
        .or_else(|| Some(Arc::new(toolpath_parts(&parse_gcode(nc, Some(&operation.name), None), numbers))))
}

/// Which parts the kept points suppress.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartMatch {
    /// The parts' indexes.
    pub matched: BTreeSet<usize>,
    /// The points no part lies at.
    pub unmatched: Vec<PartPoint>,
}

/// Which parts the kept points suppress: each point the part whose middle is nearest, within
/// `PART_MATCH_TOLERANCE`, so a point keeps its part when the toolpath is generated again (in
/// another order, or deeper with a wider cut). Points no part lies at are `unmatched`.
pub fn match_parts(parts: &[ToolpathPart], points: &[PartPoint]) -> PartMatch {
    let mut found = PartMatch::default();
    for point in points {
        let mut nearest: Option<usize> = None;
        let mut distance = PART_MATCH_TOLERANCE;
        for part in parts {
            let away = (part.center[0] - point[0]).hypot(part.center[1] - point[1]);
            if away <= distance {
                nearest = Some(part.index);
                distance = away;
            }
        }
        match nearest {
            Some(index) => {
                found.matched.insert(index);
            }
            None => found.unmatched.push(*point),
        }
    }
    found
}

/// An operation's parts and which of them it suppresses.
#[derive(Debug, Clone, PartialEq)]
pub struct SuppressedParts {
    pub parts: Arc<Vec<ToolpathPart>>,
    pub matched: BTreeSet<usize>,
    pub unmatched: Vec<PartPoint>,
}

/// An operation's parts on a machine of `numbers`, and which of them it suppresses; None for one
/// without parts.
pub fn suppressed_parts(operation: &Operation, numbers: &ToolNumbers) -> Option<SuppressedParts> {
    let parts = operation_parts(operation, numbers)?;
    let PartMatch { matched, unmatched } =
        match_parts(&parts, operation.suppressed_parts.as_deref().unwrap_or_default());
    Some(SuppressedParts { parts, matched, unmatched })
}

/// Where a part is kept while it is suppressed: its middle, to the micrometre.
pub fn part_point(part: &ToolpathPart) -> PartPoint {
    [parse_number(&fixed(part.center[0], 3)), parse_number(&fixed(part.center[1], 3))]
}

/// What an operation keeps to suppress `indices` of its parts: their middles, after the points
/// that match no part (`unmatched`), which stay until they are cleared.
pub fn suppression_points(
    parts: &[ToolpathPart],
    indices: &BTreeSet<usize>,
    unmatched: &[PartPoint],
) -> Vec<PartPoint> {
    unmatched
        .iter()
        .copied()
        .chain(parts.iter().filter(|part| indices.contains(&part.index)).map(part_point))
        .collect()
}

/// `lines.slice(start, end)` of JS, empty where it would be.
fn slice_lines<'a>(lines: &'a [&'a str], start: usize, end: usize) -> &'a [&'a str] {
    let end = end.min(lines.len());
    lines.get(start.min(end)..end).unwrap_or_default()
}

/// NC without the parts it suppresses: a comment says where each was, in place of its lines.
/// The machine gets nothing it does not run; `resolved_line` and `own_line` map between the
/// lines.
pub fn without_parts(nc: &str, parts: &[ToolpathPart], suppressed: &BTreeSet<usize>) -> String {
    if suppressed.is_empty() {
        return nc.to_owned();
    }
    let lines: Vec<&str> = nc.split('\n').collect();
    let mut kept: Vec<String> = Vec::new();
    let mut next = 0;
    for part in parts {
        if !suppressed.contains(&part.index) {
            continue;
        }
        kept.extend(
            slice_lines(&lines, next, part.start_line.saturating_sub(1))
                .iter()
                .map(|line| (*line).to_owned()),
        );
        kept.push(format!("; Suppressed: path {}", part.index + 1));
        next = part.end_line;
    }
    kept.extend(slice_lines(&lines, next, lines.len()).iter().map(|line| (*line).to_owned()));
    kept.join("\n")
}

/// The inclusive ranges of an operation's own lines its NC leaves out: each suppressed part's
/// after its first.
fn left_out_of(parts: &[ToolpathPart], points: &[PartPoint]) -> Vec<(usize, usize)> {
    let matched = match_parts(parts, points).matched;
    parts
        .iter()
        .filter(|part| matched.contains(&part.index) && part.end_line > part.start_line)
        .map(|part| (part.start_line + 1, part.end_line))
        .collect()
}

/// The ranges of an operation's own lines its NC leaves out, kept with its parts.
fn left_out(operation: &Operation, numbers: &ToolNumbers) -> LineRanges {
    let points = operation.suppressed_parts.as_deref().unwrap_or_default();
    let Some(nc) = parted_nc(operation).filter(|_| !points.is_empty()) else {
        return Arc::new(Vec::new());
    };
    with_cached(numbers, nc, &operation.name, |entry| {
        if let Some((kept, ranges)) = &entry.left_out
            && kept.as_slice() == points
        {
            return ranges.clone();
        }
        let ranges = Arc::new(left_out_of(&entry.parts, points));
        entry.left_out = Some((points.to_vec(), ranges.clone()));
        ranges
    })
    .unwrap_or_else(|| {
        let parts = toolpath_parts(&parse_gcode(nc, Some(&operation.name), None), numbers);
        Arc::new(left_out_of(&parts, points))
    })
}

/// Where a line of an operation's own NC is in the NC it resolves to, which leaves out the
/// parts it suppresses on a machine of `numbers`; None for a line it leaves out.
pub fn resolved_line(operation: &Operation, numbers: &ToolNumbers, line: usize) -> Option<usize> {
    let mut shift = 0;
    for &(first, last) in left_out(operation, numbers).iter() {
        if line < first {
            break;
        }
        if line <= last {
            return None;
        }
        shift += last - first + 1;
    }
    Some(line.saturating_sub(shift))
}

/// The line of an operation's own NC that a line of the NC it resolves to is, on a machine of
/// `numbers`.
pub fn own_line(operation: &Operation, numbers: &ToolNumbers, line: usize) -> usize {
    let mut own = line;
    for &(first, last) in left_out(operation, numbers).iter() {
        if own < first {
            break;
        }
        own += last - first + 1;
    }
    own
}
