//! Path overlays: what each setup leaves out of its program drawn faint and the selected suppressed operations drawn as toolpaths, the selected
//! operations' and sections' moves and the work origin's axis letters

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use openspindle_ports::{ItemRef, OperationId, SetupId, SetupOutline, ToolpathData};
use openspindle_scene::{self as scene, Label, LineStyle, PathRange};

use super::paths::{ACTIVE_PATH_OPACITY, PathCache, ghost_kinds};
use super::visibility::strength;
use super::{OverlayInput, paths_hidden};

/// How far from the work origin its axis letters stand, mm.
const WORK_AXIS_LABEL_DISTANCE: f64 = 20.0;

/// A toolpath and its ghosts' move kinds as the scene has them.
type GhostKinds = (Arc<ToolpathData>, Vec<Arc<[scene::MoveKind]>>);

/// Each setup's ghosts' move kinds, told apart as its toolpath's are, made once per toolpath.
#[derive(Default)]
pub(super) struct GhostCache(HashMap<SetupId, GhostKinds>);

impl GhostCache {
    /// The move kinds of each ghost of `path`, the setup's toolpath.
    fn kinds(&mut self, plate: &SetupId, path: &PathCache) -> &[Arc<[scene::MoveKind]>] {
        let entry = self.0.entry(plate.clone()).or_insert_with(|| (Arc::clone(&path.data), Vec::new()));
        if !Arc::ptr_eq(&entry.0, &path.data) || entry.1.len() != path.data.ghosts.len() {
            let kinds = path.data.ghosts.iter().map(|g| ghost_kinds(&g.from, &g.to, &g.kind)).collect();
            *entry = (Arc::clone(&path.data), kinds);
        }
        &entry.1
    }
}

/// Whether the setup suppresses the whole of `operation`, not only some of its paths.
fn suppressed(plate: &SetupOutline, operation: &OperationId) -> bool {
    plate.operations.iter().any(|op| op.id == *operation && op.suppressed)
}

/// Adds each shown setup's ghosts, placed as its paths are: the suppressed paths of the
/// operations it runs. Suppressed operations are hidden.
pub(super) fn ghosts(input: &OverlayInput<'_>, cache: &mut GhostCache, out: &mut Vec<scene::Toolpath>) {
    cache.0.retain(|id, (data, _)| input.paths.get(id).is_some_and(|path| Arc::ptr_eq(&path.data, data)));
    for (plate, layout) in input.outline.setups.iter().zip(input.layout) {
        let Some(path) = input.paths.get(&plate.id) else { continue };
        if path.data.ghosts.is_empty() || paths_hidden(plate, input.sources) {
            continue;
        }
        let kinds = cache.kinds(&plate.id, path);
        for (ghost, kind) in path.data.ghosts.iter().zip(kinds) {
            if suppressed(plate, &ghost.operation) {
                continue;
            }
            out.push(scene::Toolpath {
                placement: layout.lifted(),
                from: Arc::clone(&ghost.from),
                to: Arc::clone(&ghost.to),
                kind: Arc::clone(kind),
                opacity: 1.0,
                selected_opacity: 1.0,
                pick: None,
                cones: Arc::default(),
            });
        }
    }
}

/// Adds the moves of the selected suppressed operations, placed as their setup's paths are, at
/// the opacity of the active setup's paths when nothing of them is selected, as the views' toolpath
/// visibility shows toolpaths.
pub(super) fn selected_suppressed(
    input: &OverlayInput<'_>,
    selection: &[ItemRef],
    cache: &mut GhostCache,
    out: &mut Vec<scene::Toolpath>,
) {
    let opacity = ACTIVE_PATH_OPACITY * strength(input.sources.visibility().toolpaths);
    if opacity == 0.0 {
        return;
    }
    for item in selection {
        let ItemRef::Operation { setup: id, operation } = item else { continue };
        let mut plates = input.outline.setups.iter().zip(input.layout);
        let Some((plate, layout)) = plates.find(|(plate, _)| plate.id == *id) else { continue };
        let Some(path) = input.paths.get(id) else { continue };
        let hidden = !input.sources.hides_nothing() && input.sources.hidden(item);
        if hidden || !suppressed(plate, operation) {
            continue;
        }
        let kinds = cache.kinds(id, path);
        for (ghost, kind) in path.data.ghosts.iter().zip(kinds) {
            if ghost.operation != *operation {
                continue;
            }
            out.push(scene::Toolpath {
                placement: layout.lifted(),
                from: Arc::clone(&ghost.from),
                to: Arc::clone(&ghost.to),
                kind: Arc::clone(kind),
                opacity,
                selected_opacity: opacity,
                pick: None,
                cones: Arc::default(),
            });
        }
    }
}

/// The moves of `data` whose lines are `first..=last` (the moves' lines rise).
pub(super) fn moves_of_lines(data: &ToolpathData, first: u32, last: u32) -> Option<(u32, u32)> {
    let start = data.line.partition_point(|&line| line < first);
    let end = data.line.partition_point(|&line| line <= last);
    (end > start).then(|| (u32::try_from(start).unwrap_or(u32::MAX), u32::try_from(end).unwrap_or(u32::MAX)))
}

/// Adds the moves of the selected operations and sections but hidden operations'. `toolpath`
/// gives a setup's index in the scene's toolpaths and the index of the first of its moves that
/// toolpath draws; a setup whose paths are not drawn adds none, and moves outside what it draws
/// none.
pub(super) fn ranges(
    input: &OverlayInput<'_>,
    selection: &[ItemRef],
    toolpath: impl Fn(&SetupId) -> Option<(usize, usize)>,
    out: &mut Vec<PathRange>,
) {
    let hidden = |plate: &SetupId, operation: &OperationId| {
        !input.sources.hides_nothing()
            && input
                .sources
                .hidden(&ItemRef::Operation { setup: plate.clone(), operation: operation.clone() })
    };
    for item in selection {
        let (plate, lines) = match item {
            ItemRef::Operation { setup: plate, operation }
            | ItemRef::Section { setup: plate, operation, .. }
                if hidden(plate, operation) =>
            {
                continue;
            }
            ItemRef::Operation { setup: plate, operation } => {
                let Some(data) = input.paths.get(plate).map(|cache| &cache.data) else { continue };
                let Some(span) = data.operations.iter().find(|span| span.id == *operation) else { continue };
                (plate, (span.first_line, span.last_line))
            }
            ItemRef::Section { setup: plate, section, .. } => {
                let Some(data) = input.paths.get(plate).map(|cache| &cache.data) else { continue };
                let Some(span) = data.sections.iter().find(|span| span.id == *section) else { continue };
                (plate, (span.first_line, span.last_line))
            }
            _ => continue,
        };
        let (Some((index, first)), Some(cache)) = (toolpath(plate), input.paths.get(plate)) else { continue };
        if let Some((start, end)) = moves_of_lines(&cache.data, lines.0, lines.1) {
            // The drawn moves that stand for them, from the first the toolpath draws.
            let drawn = cache.data.drawn.drawn_range(start as usize..end as usize);
            let at = |index: usize| u32::try_from(index.saturating_sub(first)).unwrap_or(u32::MAX);
            if drawn.end > first {
                out.push(PathRange { toolpath: index, start: at(drawn.start), end: at(drawn.end) });
            }
        }
    }
}

/// Adds the X, Y and Z letters beyond each setup's work origin's axes.
pub(super) fn labels(input: &OverlayInput<'_>, out: &mut Vec<Label>) {
    for layout in input.layout {
        let frame = layout.work_frame();
        let at = |local: [f64; 3]| {
            let [x, y, z] = frame.apply(local.map(|value| value * WORK_AXIS_LABEL_DISTANCE));
            Vec3::new(x as f32, y as f32, z as f32)
        };
        let letter =
            |at: Vec3, text: &'static str, style| Label { at, text: text.into(), style, beside: false };
        out.push(letter(at([1.0, 0.0, 0.0]), "X", LineStyle::AxisX));
        out.push(letter(at([0.0, 1.0, 0.0]), "Y", LineStyle::AxisY));
        out.push(letter(at([0.0, 0.0, 1.0]), "Z", LineStyle::AxisZ));
    }
}
