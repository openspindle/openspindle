//! A program's sections: its tool changes, probing, toolpaths, pauses, messages
//! and the rest, in order, as the job and the viewer list them.

use std::collections::HashMap;
use std::sync::LazyLock;

use openspindle_machine_contract::primitives::utf16_length;
use openspindle_nc::block::{NcBlock, is_space, read_nc_block};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::machines::definition::MachineDefinition;
use crate::nc::cam_markers::{CamMarkers, cam_label};
use crate::probing::probe::ProbingSections;
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::codes::{
    MACHINE_COORDINATES, OPTIONAL_PAUSE, PAUSE, TOOL_CHANGE, is_code, is_motion, is_moving, is_program_end,
};
use openspindle_nc::gcode::{GCodeProgram, GCodeSegment};
use openspindle_nc::modal_state::{initial_modal_state, next_modal_state};
use openspindle_nc::numbers::trim_space;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SectionKind {
    ToolChange,
    Probe,
    SingleSurface,
    Scan,
    Toolpath,
    Setup,
    End,
    Metadata,
    Pause,
    Message,
}

impl SectionKind {
    /// As keys and JSON name it: "tool-change".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ToolChange => "tool-change",
            Self::Probe => "probe",
            Self::SingleSurface => "single-surface",
            Self::Scan => "scan",
            Self::Toolpath => "toolpath",
            Self::Setup => "setup",
            Self::End => "end",
            Self::Metadata => "metadata",
            Self::Pause => "pause",
            Self::Message => "message",
        }
    }
}

/// A section of a program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramSection {
    /// Stable within its range: kind, name and occurrence, independent of line numbers. A tool
    /// change is keyed by its tool's own number (see `key_tool`), not by where a table put it.
    pub key: String,
    pub kind: SectionKind,
    pub name: String,
    /// Active tool after M6; T preselection alone does not change it. The T word's value, as
    /// the program writes it.
    pub tool: Option<f64>,
    /// Inclusive one-based lines of the program. Compound blocks may share a line.
    pub start_line: usize,
    pub end_line: usize,
    /// Half-open indices into program.segments.
    pub segment_start: usize,
    pub segment_end: usize,
}

/// Inclusive one-based lines of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionRange {
    pub start_line: usize,
    pub end_line: usize,
}

/// What sections read of a machine's NC through its machine definition: its probing, its CAM's markers and its
/// probes' tool numbers.
#[derive(Clone, Copy)]
pub struct SectionMachine<'a> {
    pub probing: Option<&'a ProbingSections>,
    pub cam_markers: Option<&'a CamMarkers>,
    pub tool_numbers: &'a ToolNumbers,
}

impl<'a> From<&'a MachineDefinition> for SectionMachine<'a> {
    fn from(kit: &'a MachineDefinition) -> Self {
        Self {
            probing: kit.probing.as_ref().map(|probing| &probing.sections),
            cam_markers: kit.cam_markers.as_ref(),
            tool_numbers: &kit.tool_numbers,
        }
    }
}

#[derive(Debug, Clone)]
struct Heading {
    name: String,
}

fn valid_block(block: &NcBlock) -> bool {
    block.problem.is_none()
}

/// A T word's value as a tool number; None for one that is not a whole number, which no tool
/// table holds.
fn tool_number(value: f64) -> Option<i64> {
    (value.fract() == 0.0).then_some(value as i64)
}

/// Whether a tool, as a program's T word names it, is one of the machine's probes (`numbers`).
fn probe_slot(numbers: &ToolNumbers, tool: Option<f64>) -> bool {
    numbers.is_probe(tool.and_then(tool_number))
}

fn tool_change_name(tool: Option<f64>) -> String {
    match tool {
        None => "Tool change".to_owned(),
        Some(tool) => format!("Change to T{}", openspindle_nc::numbers::number_text(tool)),
    }
}

/// A machine-coordinate move of Z alone (`G53 G0 Z…`), such as the clearance retract compiling
/// adds: a lift to the machine's clearance, which makes no section and cuts nothing.
pub fn machine_retract(block: &NcBlock) -> bool {
    block.words.iter().any(|word| is_code(word, 'G', MACHINE_COORDINATES))
        && block.words.iter().all(|word| !is_moving(word) || word.letter == 'Z')
}

/// Whether text holds a character JavaScript's `.` does not match, other than CR and LF.
fn has_line_separator(text: &str) -> bool {
    text.contains(['\u{2028}', '\u{2029}'])
}

/// What a comment on a line of its own says; None for a line that is not one
/// (`^\s*;\s*(.*?)\s*$`, then `^\s*\(\s*(.*?)\s*\)\s*$`).
fn comment_text(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(is_space);
    if let Some(text) = rest.strip_prefix(';') {
        let text = text.trim_matches(is_space);
        return (!has_line_separator(text)).then_some(text);
    }
    let inner = rest.strip_prefix('(')?.trim_end_matches(is_space).strip_suffix(')')?;
    let text = inner.trim_matches(is_space);
    (!has_line_separator(text)).then_some(text)
}

/// Comments about the program or its tools rather than headings of its toolpaths.
static NOT_HEADINGS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(
        r"(?i)(?:thumbnail|preview|verified|warning|stock|created|material setup|manual nc|tool change|collet|paused|suppressed|feedrate|diameter)",
    )
});

static EXPLICIT_HEADING: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"(?i)^(?:begin\s+)?(?:operation|toolpath|strategy)\s*[:=]\s*(.+)$"));

/// A heading by its toolpath's kind. JavaScript's `(?:\b|(?=\d))` after a word character is any
/// next character but a letter or `_`, or the end.
static KIND_HEADING: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(
        r"(?i)^(?:(?:2d|3d)\s+)?(?:adaptive|contour|pocket|profile|facing|face|bore|drill(?:ing)?|engraving|engrave|trace|parallel|scallop|roughing|finishing|rest machining|[0-9A-Za-z_-]+(?:\s+[0-9A-Za-z_-]+){0,2}\s+mounting holes)(?:$|[^A-Za-z_])",
    )
});

/// A fixed pattern; None never happens, and matches nothing.
fn regex(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

fn matches(pattern: &Option<Regex>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|pattern| pattern.is_match(text))
}

/// Conservative CAM headings, not arbitrary comments, tool descriptions or thumbnails.
fn comment_heading(line: &str) -> Option<Heading> {
    if utf16_length(line) > 200 {
        return None;
    }
    let text = cam_label(comment_text(line))?;
    if matches(&NOT_HEADINGS, &text) {
        return None;
    }
    if let Some(explicit) = EXPLICIT_HEADING.as_ref().and_then(|pattern| pattern.captures(&text)) {
        let name = explicit.get(1).map_or("", |name| name.as_str());
        if !has_line_separator(name) {
            return Some(Heading { name: trim_space(name).to_owned() });
        }
    }
    matches(&KIND_HEADING, &text).then_some(Heading { name: text })
}

/// `^T\d`, case-insensitive.
fn starts_with_tool(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes.first(), Some(b'T' | b't')) && bytes.get(1).is_some_and(u8::is_ascii_digit)
}

/// A tool's description in a comment: "T1  Spiral O Metal 3.175*12mm".
fn describes_tool(line: &str) -> bool {
    starts_with_tool(comment_text(line).unwrap_or(""))
}

/// A heading by where it stands, as Autodesk Fusion's posts start each operation with its name,
/// whatever the name is: a comment on a line of its own, not among other comments, with the
/// operation's code after it (or the description of the tool it changes to first). After a
/// blank line; after other code only when the operation's tool change follows, as a comment
/// between two blocks is more often an instruction, such as a tool to remove. It names
/// something: not a tool's description, a marker, a separator or the program itself, which the
/// first line names.
fn standing_heading(lines: &[String], blocks: &[NcBlock], index: usize) -> Option<Heading> {
    if index == 0 || utf16_length(&lines[index]) > 200 {
        return None;
    }
    let text = cam_label(comment_text(&lines[index]))?;
    if utf16_length(&text) > 80
        || !text.bytes().any(|byte| byte.is_ascii_alphabetic())
        || starts_with_tool(&text)
        || text.starts_with('@')
        || matches(&NOT_HEADINGS, &text)
    {
        return None;
    }
    let previous = &lines[index - 1];
    if comment_text(previous).is_some() {
        return None;
    }
    let mut next = index + 1;
    while next < lines.len() && (trim_space(&lines[next]).is_empty() || describes_tool(&lines[next])) {
        next += 1;
    }
    if next >= lines.len() || comment_text(&lines[next]).is_some() {
        return None;
    }
    let changes_tool = blocks[next].has('M', TOOL_CHANGE);
    if !trim_space(previous).is_empty() && !changes_tool { None } else { Some(Heading { name: text }) }
}

/// The text up to `limit` UTF-16 units, as `slice(0, limit)` takes it; a character the limit
/// would split is left out.
fn utf16_prefix(text: &str, limit: usize) -> &str {
    let mut length = 0;
    for (index, character) in text.char_indices() {
        length += character.len_utf16();
        if length > limit {
            return &text[..index];
        }
    }
    text
}

/// The touch-off being read: from its first touch to the last block that continues it.
struct Touching {
    start: usize,
    end: usize,
    name: String,
}

/// What building a range's sections has read so far.
struct Builder<'p> {
    segments: &'p [GCodeSegment],
    lines: &'p [String],
    blocks: &'p [NcBlock],
    tool_numbers: &'p ToolNumbers,
    first: usize,
    metadata_only: bool,
    sections: Vec<ProgramSection>,
    key_counts: HashMap<String, usize>,
    active_tool: Option<f64>,
    heading: Option<Heading>,
    start_line: usize,
    path_count: usize,
    touching: Option<Touching>,
}

impl Builder<'_> {
    /// The first segment on or after a line; the program's segments are in line order.
    fn lower_segment(&self, line: usize) -> usize {
        self.segments.partition_point(|segment| segment.line < line)
    }

    /// Lines `from..=to` of the range, as indexes into its lines.
    fn span(&self, from: usize, to: usize) -> std::ops::Range<usize> {
        let start = (from - self.first).min(self.lines.len());
        start..(to + 1 - self.first).clamp(start, self.lines.len())
    }

    /// A section of lines `from..=to`, with the segments it holds; keyed by `key_name`, else
    /// its name.
    fn push_with(
        &mut self,
        kind: SectionKind,
        name: String,
        (from, to): (usize, usize),
        tool: Option<f64>,
        segments: (usize, usize),
        key_name: Option<String>,
    ) {
        if from > to {
            return;
        }
        let key = format!("{}:{}", kind.as_str(), key_name.as_deref().unwrap_or(&name));
        let count = self.key_counts.entry(key.clone()).or_insert(0);
        *count += 1;
        self.sections.push(ProgramSection {
            key: format!("{key}#{count}"),
            kind,
            name,
            tool,
            start_line: from,
            end_line: to,
            segment_start: segments.0,
            segment_end: segments.1,
        });
    }

    fn push(&mut self, kind: SectionKind, name: String, from: usize, to: usize, tool: Option<f64>) {
        let segments = (self.lower_segment(from), self.lower_segment(to + 1));
        self.push_with(kind, name, (from, to), tool, segments, None);
    }

    /// An event on one line, with no segments of its own: they start at `segment`.
    fn push_event(&mut self, kind: SectionKind, name: String, line: usize, segment: usize) {
        self.push_with(kind, name, (line, line), self.active_tool, (segment, segment), None);
    }

    fn flush(&mut self, end_line: usize, before_tool_change: bool, force: Option<SectionKind>) {
        if end_line < self.start_line {
            return;
        }
        let span = self.span(self.start_line, end_line);
        if !self.lines[span.clone()].iter().any(|line| !trim_space(line).is_empty()) {
            self.start_line = end_line + 1;
            return;
        }
        let segment_start = self.lower_segment(self.start_line);
        let segment_end = self.lower_segment(end_line + 1);
        let has_segments = segment_end > segment_start;
        let has_cut =
            self.segments[segment_start..segment_end.max(segment_start)].iter().any(|segment| !segment.rapid);
        let span_blocks = &self.blocks[span];
        let has_code = span_blocks.iter().any(|block| !block.code.is_empty());
        // A retract to the machine's clearance moves nothing that makes a section.
        let omitted_motion = span_blocks.iter().any(|block| {
            valid_block(block)
                && !machine_retract(block)
                && block.words.iter().any(|word| word.letter == 'G' && is_motion(word.value))
                && block.words.iter().any(is_moving)
        });
        let kind = if let Some(force) = force {
            force
        } else if self.metadata_only {
            SectionKind::Metadata
        } else if (has_segments || omitted_motion) && !(before_tool_change && !has_cut) {
            // Feed moves with a probe (T0, or the 3D probe's slot) trace; they never cut.
            if probe_slot(self.tool_numbers, self.active_tool) && has_cut {
                SectionKind::Scan
            } else {
                SectionKind::Toolpath
            }
        } else if has_code || self.heading.is_some() {
            SectionKind::Setup
        } else {
            SectionKind::Metadata
        };
        let name = match (kind, &self.heading) {
            (SectionKind::Toolpath, Some(heading)) => heading.name.clone(),
            (SectionKind::Toolpath, None) => {
                self.path_count += 1;
                format!("Toolpath {}", self.path_count)
            }
            (SectionKind::Scan, _) => "Probe scan".to_owned(),
            (SectionKind::End, _) => "Program end".to_owned(),
            (SectionKind::Metadata, _) => "Program notes".to_owned(),
            (_, Some(heading)) => format!("Prepare {}", heading.name),
            (_, None) => "Program setup".to_owned(),
        };
        let tool = if kind == SectionKind::Metadata { None } else { self.active_tool };
        self.push_with(kind, name, (self.start_line, end_line), tool, (segment_start, segment_end), None);
        self.start_line = end_line + 1;
    }

    fn close_single_surface(&mut self) {
        let Some(Touching { start, end, name }) = self.touching.take() else { return };
        self.push(SectionKind::SingleSurface, name, start, end, self.active_tool);
        self.start_line = end + 1;
    }
}

/// Ordered sections of a program (or of one line range of it, all of it with None). The
/// toolpath markers of the machine's CAM have priority; named CAM comments, headings standing as
/// Autodesk Fusion's posts write them, and actual M6 blocks provide fallback boundaries. The
/// machine's probing names its grids and touch-offs (`MachineProbing::sections`). Rapids stay
/// with their path except preparation moves immediately before a tool change. No section is
/// inferred from individual retracts, layers or feed changes.
///
/// `key_tool` gives the number a tool change's key uses for a tool the program selects: a
/// compiled setup rewrites T words through its tool table, and keys follow the operation's own
/// numbers so renumbering the table does not change them. Names show the program's number.
pub fn build_program_sections(
    program: &GCodeProgram,
    machine: SectionMachine<'_>,
    range: Option<SectionRange>,
    key_tool: &dyn Fn(f64) -> f64,
) -> Vec<ProgramSection> {
    let range = range.unwrap_or(SectionRange { start_line: 1, end_line: program.lines.len() });
    let segments = program.segments.as_slice();
    let first = range.start_line.max(1);
    let last = program.lines.len().min(range.end_line);
    let lines = program.lines.get(first - 1..last.max(first - 1)).unwrap_or(&[]);
    if !lines.iter().any(|line| !trim_space(line).is_empty()) {
        return vec![];
    }
    let probing = machine.probing;
    let single_surface = |block: &NcBlock, tool: Option<f64>| {
        probing.and_then(|probing| (probing.single_surface)(block, tool.and_then(tool_number)))
    };
    let probes_grid = |block: &NcBlock| probing.is_some_and(|probing| (probing.probes_grid)(block));
    let waits = |block: &NcBlock| probing.is_some_and(|probing| (probing.waits)(block));
    // Without its CAM's toolpath markers, headings in comments name the toolpaths.
    let toolpaths = machine.cam_markers.and_then(|markers| (markers.toolpaths)(lines));
    let blocks: Vec<NcBlock> = lines.iter().map(|line| read_nc_block(line)).collect();
    let lower = |line: usize| segments.partition_point(|segment| segment.line < line);
    let metadata_only = lower(last + 1) == lower(first)
        && !blocks.iter().any(|block| {
            valid_block(block)
                && block.words.iter().any(|word| {
                    (word.letter == 'G' && is_motion(word.value)) || is_code(word, 'M', TOOL_CHANGE)
                })
        })
        && !blocks
            .iter()
            .any(|block| valid_block(block) && (single_surface(block, None).is_some() || probes_grid(block)));
    let mut builder = Builder {
        segments,
        lines,
        blocks: &blocks,
        tool_numbers: machine.tool_numbers,
        first,
        metadata_only,
        sections: vec![],
        key_counts: HashMap::new(),
        active_tool: None,
        heading: None,
        start_line: first,
        path_count: 0,
        touching: None,
    };
    let mut state = initial_modal_state();
    let mut ended = false;
    for (index, text) in lines.iter().enumerate() {
        let line = first + index;
        let block = &blocks[index];
        if ended {
            continue;
        }
        state = next_modal_state(&state, block);
        let named = match &toolpaths {
            Some(toolpaths) => toolpaths.get(&index).map(|name| Heading { name: name.clone() }),
            None => comment_heading(text).or_else(|| standing_heading(lines, &blocks, index)),
        };
        if let Some(named) = named {
            builder.close_single_surface();
            builder.flush(line - 1, false, None);
            builder.heading = Some(named);
            builder.start_line = line;
        }
        if !valid_block(block) {
            continue;
        }
        if builder.touching.is_some() {
            // Comments neither extend a touch-off nor end it.
            if block.words.is_empty() {
                continue;
            }
            if probing.is_some_and(|probing| (probing.continues_single_surface)(block)) {
                if let Some(touching) = &mut builder.touching {
                    touching.end = line;
                }
                continue;
            }
            builder.close_single_surface();
        }
        if let Some(touch_name) = single_surface(block, builder.active_tool) {
            // A wait for the moves before it (M400), with nothing but comments since the last
            // section, is the touch's own start.
            let before = &blocks[builder.span(builder.start_line, line - 1)];
            let waited =
                before.iter().any(waits) && before.iter().all(|item| item.words.is_empty() || waits(item));
            if !waited {
                builder.flush(line - 1, false, None);
            }
            let start = if waited { builder.start_line } else { line };
            builder.touching = Some(Touching { start, end: line, name: touch_name });
            continue;
        }
        if let Some(message) = &block.message {
            builder.flush(line - 1, false, None);
            let message = trim_space(message);
            let name = if utf16_length(message) > 160 {
                format!("{}…", utf16_prefix(message, 157))
            } else if message.is_empty() {
                "Message".to_owned()
            } else {
                message.to_owned()
            };
            let segment = builder.lower_segment(line);
            builder.push_event(SectionKind::Message, name, line, segment);
            builder.start_line = line + 1;
            continue;
        }
        let changes = block.words.iter().filter(|word| is_code(word, 'M', TOOL_CHANGE)).count();
        if changes > 0 {
            builder.flush(line - 1, true, None);
            builder.active_tool = state.active_tool;
            let segment = builder.lower_segment(line);
            let own_tool = builder.active_tool.map(key_tool);
            for _ in 0..changes {
                builder.push_with(
                    SectionKind::ToolChange,
                    tool_change_name(builder.active_tool),
                    (line, line),
                    builder.active_tool,
                    (segment, segment),
                    Some(tool_change_name(own_tool)),
                );
            }
            // A compound M6 + motion block belongs to both the event and the path.
            builder.start_line = if builder.lower_segment(line + 1) > segment { line } else { line + 1 };
        }
        if probes_grid(block) {
            builder.flush(line - 1, false, None);
            let segment = builder.lower_segment(line);
            builder.push_event(SectionKind::Probe, "Height map probing".to_owned(), line, segment);
            builder.start_line = line + 1;
        }
        let pauses: Vec<f64> = block
            .words
            .iter()
            .filter(|word| is_code(word, 'M', PAUSE) || is_code(word, 'M', OPTIONAL_PAUSE))
            .map(|word| word.value)
            .collect();
        if !pauses.is_empty() {
            let has_motion = builder.lower_segment(line + 1) > builder.lower_segment(line);
            builder.flush(if has_motion { line } else { line - 1 }, false, None);
            let segment = builder.lower_segment(line + 1);
            for pause in pauses {
                let name = if pause == PAUSE { "Pause (M0)" } else { "Optional pause (M1)" };
                builder.push_event(SectionKind::Pause, name.to_owned(), line, segment);
            }
            builder.start_line = line + 1;
        }
        if block.words.iter().any(is_program_end) {
            let has_motion = builder.lower_segment(line + 1) > builder.lower_segment(line);
            builder.flush(if has_motion { line } else { line - 1 }, false, None);
            let segment = builder.lower_segment(line + 1);
            builder.push_event(SectionKind::End, "Program end".to_owned(), line, segment);
            builder.start_line = line + 1;
            ended = true;
        }
    }
    builder.close_single_surface();
    builder.flush(last, false, ended.then_some(SectionKind::Metadata));
    builder.sections
}
