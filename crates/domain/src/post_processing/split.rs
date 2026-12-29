//! Splitting a program into parts, one per toolpath.

use std::collections::HashMap;

use openspindle_nc::block::NcBlock;
use serde::{Deserialize, Serialize};

use crate::compile::sections::{SectionKind, SectionMachine, build_program_sections};
use openspindle_nc::codes::{SPINDLE_CLOCKWISE, TOOL_CHANGE};
use openspindle_nc::gcode::parse_gcode;
use openspindle_nc::modal_state::{ModalState, initial_modal_state, modal_states};
use openspindle_nc::program_lines::{ProgramLines, program_lines};
use openspindle_nc::writer::{NcLine, PLAIN};

/// Where one part of a split program starts, and what it is called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitPart {
    pub start_line: usize,
    pub name: String,
}

/// Sections that start a part of their own when splitting.
fn is_work(kind: SectionKind) -> bool {
    matches!(
        kind,
        SectionKind::Toolpath | SectionKind::Probe | SectionKind::SingleSurface | SectionKind::Scan
    )
}

/// The state before each of `starts`, one-based lines.
fn states_at(program: &ProgramLines, starts: &[usize]) -> Vec<ModalState> {
    let states = modal_states(&program.blocks);
    starts
        .iter()
        .map(|start| states.get(start.saturating_sub(1)).copied().unwrap_or_else(initial_modal_state))
        .collect()
}

/// A line with nothing to run: blank, or a comment, such as a heading naming what follows.
fn is_note(program: &ProgramLines, line: usize) -> bool {
    line.checked_sub(1)
        .and_then(|index| program.blocks.get(index))
        .is_some_and(|block| block.words.is_empty() && block.delimiter.is_none() && block.problem.is_none())
}

/// Parts that split the program, or none when they would not stand on their own. Each starts
/// at the notes right before it, so a toolpath's heading goes with it.
fn usable(program: &ProgramLines, found: Vec<SplitPart>) -> Vec<SplitPart> {
    if found.len() < 2 {
        return vec![];
    }
    let previous_starts: Vec<usize> = found.iter().map(|part| part.start_line).collect();
    let parts: Vec<SplitPart> = found
        .into_iter()
        .enumerate()
        .map(|(index, part)| {
            let Some(previous) = index.checked_sub(1).and_then(|before| previous_starts.get(before)) else {
                return part;
            };
            let mut start = part.start_line;
            while start.saturating_sub(1) > *previous && is_note(program, start - 1) {
                start -= 1;
            }
            SplitPart { start_line: start, ..part }
        })
        .collect();
    let starts: Vec<usize> = parts.iter().map(|part| part.start_line).collect();
    let states = states_at(program, &starts);
    if states.iter().any(|state| state.distance == Some(91)) { vec![] } else { parts }
}

/// Parts named apart: a name that comes again gets its count, "T1 (2)".
fn named_apart(parts: Vec<SplitPart>) -> Vec<SplitPart> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    parts
        .into_iter()
        .map(|part| {
            let count = counts.entry(part.name.clone()).or_insert(0);
            *count += 1;
            if *count == 1 { part } else { SplitPart { name: format!("{} ({count})", part.name), ..part } }
        })
        .collect()
}

/// A program's parts: one per toolpath and probing, each starting at the tool change right
/// before it. A program that does not split into two parts or more has none, and neither does
/// one with a part that would start with relative moves (G91), which could not start where the
/// program left the tool.
pub fn split_parts<'a>(text: &str, machine: impl Into<SectionMachine<'a>>) -> Vec<SplitPart> {
    let program = program_lines(text);
    let sections = build_program_sections(&parse_gcode(text, None, None), machine.into(), None, &|tool| tool);
    let mut toolpath: Vec<SplitPart> = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if !is_work(section.kind) {
            continue;
        }
        // A tool change right before a toolpath goes with it.
        let previous = index.checked_sub(1).and_then(|before| sections.get(before));
        let start = match previous {
            Some(previous) if previous.kind == SectionKind::ToolChange => previous.start_line,
            _ => section.start_line,
        };
        toolpath.push(SplitPart {
            start_line: if toolpath.is_empty() { 1 } else { start },
            name: section.name.clone(),
        });
    }
    named_apart(usable(&program, toolpath))
}

fn changes_tool(block: &NcBlock) -> bool {
    block.has('M', TOOL_CHANGE)
}

/// What a part sets before its own lines, as the program had it where the part starts: its
/// modes, the tool and the running spindle (unless the part starts by changing tools), the feed
/// and the motion mode. Combining ends every operation with the spindle stopped, and requires
/// each to select its tool, speed and feed.
fn preamble(state: &ModalState, blocks: &[NcBlock]) -> Vec<String> {
    let modes = [
        state.units.map(f64::from),
        state.distance.map(f64::from),
        state.plane.map(f64::from),
        state.work_offset,
    ];
    let mut lines: Vec<NcLine> = vec![];
    let mut set = modes.into_iter().flatten();
    if let Some(first) = set.next() {
        lines.push(set.fold(NcLine::g(first), NcLine::then_g));
    }
    let first = blocks.iter().find(|block| !block.words.is_empty() && block.problem.is_none());
    if !first.is_some_and(changes_tool) {
        if let Some(tool) = state.active_tool {
            lines.push(NcLine::tool(tool).then_m(TOOL_CHANGE));
        }
        if let Some(speed) = state.spindle_speed.filter(|_| state.spindle_on) {
            lines.push(NcLine::speed(speed).then_m(SPINDLE_CLOCKWISE));
        }
    }
    if let Some(feed) = state.feed {
        lines.push(NcLine::feed_rate(feed));
    }
    if let Some(motion) = state.motion {
        lines.push(NcLine::g(f64::from(motion)));
    }
    lines.iter().map(|line| line.write(&PLAIN)).collect()
}

/// `items[start..end]` as JavaScript's `slice` takes it, clamped to the items.
fn slice<T>(items: &[T], start: usize, end: usize) -> &[T] {
    let end = end.min(items.len());
    items.get(start.min(end)..end).unwrap_or(&[])
}

/// The NC of each part: from its start to the next part's, after what it must set again.
pub fn split_program(text: &str, parts: &[SplitPart]) -> Vec<String> {
    let program = program_lines(text);
    let starts: Vec<usize> = parts.iter().map(|part| part.start_line).collect();
    let states = states_at(&program, &starts);
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let end = parts.get(index + 1).map_or(program.lines.len() + 1, |next| next.start_line);
            let start = part.start_line.saturating_sub(1);
            let lines = slice(&program.lines, start, end.saturating_sub(1));
            if index == 0 {
                return lines.join("\n");
            }
            let blocks = slice(&program.blocks, start, end.saturating_sub(1));
            let state = states.get(index).copied().unwrap_or_else(initial_modal_state);
            let mut out = preamble(&state, blocks);
            out.extend(lines.iter().cloned());
            out.join("\n")
        })
        .collect()
}
