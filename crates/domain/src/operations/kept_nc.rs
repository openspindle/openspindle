//! The operation kinds that keep their NC (`generated: false`): NC files, PCB operations and
//! What they machine is where a setup cuts, which probing fits to, so nothing here reads probing: probing methods
//! measure a setup's machining through this module while the registry of every kind
//! (`OPERATION_KINDS`) holds their methods.

use openspindle_nc::block::{NcBlock, is_space, read_nc_block};

use super::kinds::{OperationKind, ResolveContext, ResolvedNc, not_of_kind};
use super::operation::{Operation, OperationSource, Phase, SourceKind};
use super::toolpath_parts::{suppressed_parts, without_parts};
use crate::compile::generation::Unplannable;
use crate::compile::nc_unit::{PLAIN_NC, without_closing_park};
use crate::machines::definition::MachineDefinition;
use crate::setup::setup::Setup;
use openspindle_nc::codes::TOOL_CHANGE;
use openspindle_nc::writer::{NcLine, PCB2GCODE};

fn plain(nc: String) -> ResolvedNc {
    ResolvedNc { nc, policy: PLAIN_NC, review_lines: Vec::new() }
}

/// The context for resolving kinds that keep their NC (files and PCB, `generated: false`): the
/// machine definition alone, as their NC never reads the tool library.
pub fn kept_nc_context(kit: &MachineDefinition) -> ResolveContext<'_> {
    ResolveContext { definition: kit, tools: &[] }
}

pub static FILE_KIND: OperationKind = OperationKind {
    kind: SourceKind::File,
    label: "NC File",
    verbatim: true,
    generated: false,
    phase: |_| Phase::Machining,
    tools: None,
    resolve: |operation, _plate, context| match &operation.source {
        OperationSource::File(source) => Ok(plain(if source.park {
            source.nc.clone()
        } else {
            without_closing_park(&source.nc, context.definition)
        })),
        _ => Err(not_of_kind(operation)),
    },
};

/// The number of a line's word `letter` (its first) as the line writes it; None without one.
fn word_text<'a>(line: &'a str, block: &NcBlock, letter: char) -> Option<&'a str> {
    let word = block.word(letter)?;
    line.get(word.start + 1..word.end).map(|number| number.trim_start_matches(is_space))
}

/// Whether a line moves in X or Y.
fn moves_xy(block: &NcBlock) -> bool {
    block.word('X').is_some() || block.word('Y').is_some()
}

/// JS's `split(/\r?\n/)`.
fn split_lines(nc: &str) -> Vec<&str> {
    nc.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect()
}

/// pcb2gcode's program with travel over where each tool starts cutting, after the change to it:
/// pcb2gcode goes down to its travel height wherever the change left the tool, then moves in X
/// and Y. Before that descent the tool goes to its tool change height (the Z it retracted to for
/// the change) and over its first move there, every axis in the line.
fn with_travel_after_changes(nc: &str) -> String {
    let lines = split_lines(nc);
    let blocks: Vec<NcBlock> = lines.iter().map(|line| read_nc_block(line)).collect();
    let mut output: Vec<String> = Vec::with_capacity(lines.len());
    let mut z: Option<&str> = None;
    let mut changed_at: Option<&str> = None;
    for (index, (line, block)) in lines.iter().zip(&blocks).enumerate() {
        let line_z = word_text(line, block, 'Z');
        if let Some(height) = changed_at
            && (moves_xy(block) || line_z.is_some())
        {
            changed_at = None;
            if !moves_xy(block) {
                let first = (index + 1..lines.len())
                    .find(|later| blocks[*later].has('M', TOOL_CHANGE) || moves_xy(&blocks[*later]));
                if let Some(first) = first.filter(|first| !blocks[*first].has('M', TOOL_CHANGE))
                    && let (Some(x), Some(y)) = (
                        word_text(lines[first], &blocks[first], 'X'),
                        word_text(lines[first], &blocks[first], 'Y'),
                    )
                {
                    output.push(NcLine::rapid().axis_written('Z', height).write(&PCB2GCODE));
                    output.push(
                        NcLine::rapid()
                            .axis_written('X', x)
                            .axis_written('Y', y)
                            .axis_written('Z', height)
                            .write(&PCB2GCODE),
                    );
                }
            }
        }
        if block.has('M', TOOL_CHANGE)
            && let Some(z) = z
        {
            changed_at = Some(z);
        }
        if let Some(line_z) = line_z {
            z = Some(line_z);
        }
        output.push((*line).to_owned());
    }
    output.join("\n")
}

/// A PCB operation's program without the parts it suppresses (`without_parts`), going over where
/// each tool starts cutting before it goes down (`with_travel_after_changes`).
fn resolve_pcb(
    operation: &Operation,
    _plate: &Setup,
    context: &ResolveContext<'_>,
) -> super::kinds::Resolution {
    let OperationSource::Pcb(source) = &operation.source else {
        return Err(not_of_kind(operation));
    };
    let Some(nc) = &source.nc else {
        return Err(Unplannable::Pending { operation_id: operation.id.clone() });
    };
    let parts = operation
        .suppressed_parts
        .as_ref()
        .filter(|points| !points.is_empty())
        .and_then(|_| suppressed_parts(operation, &context.definition.tool_numbers));
    let kept = match &parts {
        Some(parts) => without_parts(nc, &parts.parts, &parts.matched),
        None => nc.clone(),
    };
    Ok(plain(with_travel_after_changes(&kept)))
}

pub static PCB_KIND: OperationKind = OperationKind {
    kind: SourceKind::Pcb,
    label: "PCB",
    verbatim: true,
    generated: false,
    phase: |_| Phase::Machining,
    tools: None,
    resolve: resolve_pcb,
};

/// The kind of an operation that keeps its NC; None for a probing operation, which generates
/// its NC in the setup phase.
fn kept_nc_kind_of(operation: &Operation) -> Option<&'static OperationKind> {
    match operation.source.kind() {
        SourceKind::File => Some(&FILE_KIND),
        SourceKind::Pcb => Some(&PCB_KIND),
        SourceKind::Probing => None,
    }
}

/// The NC of a setup's operations outside the setup phase, those that machine it, in order; None
/// for one whose NC does not resolve. Where a setup cuts is measured from them
/// (`setup_machining`). Only kinds that keep their NC machine (the probing kinds are setup), so
/// they resolve without the library (`kept_nc_context`).
pub fn machining_programs(plate: &Setup, kit: &MachineDefinition) -> Vec<Option<String>> {
    let context = kept_nc_context(kit);
    plate
        .operations
        .iter()
        .filter_map(|operation| {
            let kind = kept_nc_kind_of(operation)?;
            if (kind.phase)(operation) == Phase::Setup {
                return None;
            }
            Some((kind.resolve)(operation, plate, &context).ok().map(|resolved| resolved.nc))
        })
        .collect()
}
