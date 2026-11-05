//! The tools standing at the selected toolpaths' entries (Prepare only): for each selected
//! operation (or, when some of its toolpaths are chosen, each of those), its tool where its
//! moves begin, over its entry cone where it has one, so the user sees what cuts there. A
//! probing operation's probe stands where its own first probe move starts. Suppressed and hidden
//! operations show none, nor do hidden toolpaths. Display only: never picked, and not in the Job
//! or Device views (`SceneInput::standing_tools`).

use std::collections::HashMap;
use std::ops::Range;

use glam::Vec3;
use openspindle_ports::{ItemRef, OperationId, Outline, SectionKind, SetupId, SetupOutline, Visibility};
use openspindle_scene::{self as scene, ConeKind, StandingTool};

use super::overlays::moves_of_lines;
use super::paths::{PathCache, entry, probes};
use super::tool_model::{ToolMemo, tool_at};
use super::{SceneSources, SetupLayout, paths_hidden};

/// What the standing tools are built from.
pub(super) struct StandingInput<'a> {
    pub outline: &'a Outline,
    pub layout: &'a [SetupLayout],
    pub paths: &'a HashMap<SetupId, PathCache>,
    pub sources: &'a dyn SceneSources,
    pub tools: &'a ToolMemo,
    pub selection: &'a [ItemRef],
}

/// The selected operations' and sections' tools at their entries, in the setups' and their
/// programs' order, each place once.
pub(super) fn build(input: &StandingInput<'_>) -> Vec<StandingTool> {
    if input.sources.visibility().toolpaths == Visibility::Hide {
        return Vec::new();
    }
    let mut placed: Vec<(usize, usize, StandingTool)> = Vec::new();
    for item in input.selection {
        let (plate_id, operation, lines) = match item {
            ItemRef::Operation { setup: plate, operation } => {
                // Choosing a toolpath selects its operation with it: then only the toolpaths
                // chosen stand.
                let chosen = |other: &ItemRef| match other {
                    ItemRef::Section { setup: of, operation: op, .. } => of == plate && op == operation,
                    _ => false,
                };
                if input.selection.iter().any(chosen) {
                    continue;
                }
                let Some(cache) = input.paths.get(plate) else { continue };
                let Some(span) = cache.data.operations.iter().find(|span| span.id == *operation) else {
                    continue;
                };
                (plate, operation, (span.first_line, span.last_line))
            }
            ItemRef::Section { setup: plate, operation, section } => {
                let Some(cache) = input.paths.get(plate) else { continue };
                let Some(span) = cache.data.sections.iter().find(|span| span.id == *section) else {
                    continue;
                };
                (plate, operation, (span.first_line, span.last_line))
            }
            _ => continue,
        };
        let Some(index) = input.outline.setups.iter().position(|p| p.id == *plate_id) else { continue };
        let (Some(plate), Some(layout), Some(cache)) =
            (input.outline.setups.get(index), input.layout.get(index), input.paths.get(plate_id))
        else {
            continue;
        };
        if !shows(plate, operation, input.sources) {
            continue;
        }
        let Some((start, end)) = moves_of_lines(&cache.data, lines.0, lines.1) else { continue };
        let drawn = cache.data.drawn.drawn_range(start as usize..end as usize);
        let Some((at, over_cone)) = stand(cache, drawn) else { continue };
        let Some(line) = cache.data.drawn_line(at) else { continue };
        let Some(number) = tool_at(&cache.data, line) else { continue };
        let (first, count) = input.tools.parts(plate_id, number);
        let Some(point) = cache.data.drawn.from.get(at) else { continue };
        let tool = StandingTool {
            first,
            count,
            at: layout.lifted().transform_point3(Vec3::from_array(*point)),
            over_cone,
        };
        if !placed.iter().any(|(_, _, other)| *other == tool) {
            placed.push((index, at, tool));
        }
    }
    placed.sort_by_key(|&(plate, at, _)| (plate, at));
    placed.into_iter().map(|(_, _, tool)| tool).collect()
}

/// Whether `operation`'s tool may stand: its setup's paths show, and it is neither suppressed
/// nor hidden.
fn shows(plate: &SetupOutline, operation: &OperationId, sources: &dyn SceneSources) -> bool {
    let suppressed = plate.operations.iter().any(|op| op.id == *operation && op.suppressed);
    let hidden = !sources.hides_nothing()
        && sources.hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: operation.clone() });
    !suppressed && !hidden && !paths_hidden(plate, sources)
}

/// Where in drawn moves `moves` the tool stands, and whether over an entry cone: a probing
/// operation's probe where its first probe move starts, any other tool at the moves' entry.
fn stand(cache: &PathCache, moves: Range<usize>) -> Option<(usize, bool)> {
    let data = &cache.data;
    let drawn = &data.drawn;
    let probing = drawn.operation.get(moves.start).is_some_and(|&index| probes(data, index));
    if probing {
        // Its own probing, not the tool setter's touches in the tool change before it.
        let probe = |i: &usize| cache.kind.get(*i) == Some(&scene::MoveKind::Probe);
        let own = |i: &usize| {
            data.drawn_line(*i).is_some_and(|line| {
                data.sections.iter().any(|section| {
                    (section.first_line..=section.last_line).contains(&line)
                        && matches!(
                            section.kind,
                            SectionKind::Probe | SectionKind::SingleSurface | SectionKind::Scan
                        )
                })
            })
        };
        let first = moves.clone().filter(probe).find(own).or_else(|| moves.clone().find(probe))?;
        return Some((first, false));
    }
    let at = entry(&drawn.from, &drawn.to, &cache.kind, moves)?;
    let point = drawn.from.get(at)?;
    let over_cone = cache.cones.iter().any(|cone| cone.kind == ConeKind::Entry && cone.at == *point);
    Some((at, over_cone))
}
