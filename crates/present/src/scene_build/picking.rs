//! The highlight while picking: the edges an
//! outline traces and the one under the pointer, the outline of the path under the pointer, or
//! a mark where a start placed freely would go (the targets a start snaps to are marked over the
//! view). Added to the overlay and mark layers, which come back as they were when nothing is
//! picked.

use openspindle_ports::ParamKey;
use std::sync::Arc;

use openspindle_app::{PickHover, PickMode};
use openspindle_ports::composition::GeometryRef;
use openspindle_ports::{DatumTargetOutline, ItemRef, ParamValue, SetupOutline, ToolpathData, Visibility};
use openspindle_scene::{LineStyle, Mark, Segment};

use super::convert::arc_id;
use super::coordinate::point_mark;
use super::paths::PathCache;
use super::{SceneInput, SceneSources, SetupLayout};

/// What is picked and what a click would pick now (`PrepareView::picking`, `pick_hover`).
#[derive(Clone, Debug, PartialEq)]
pub struct PickingInput {
    pub mode: PickMode,
    pub hover: Option<PickHover>,
}

/// What the highlighted layers were made from; the base layers and the toolpath are held, so
/// their addresses identify them.
struct Key {
    overlays: Arc<Vec<Segment>>,
    marks: Arc<Vec<Mark>>,
    outline: usize,
    layout: u64,
    paths: Option<Arc<ToolpathData>>,
    input: PickingInput,
}

/// The last layers with the highlight, and what they were made from.
#[derive(Default)]
pub(super) struct PickingMemo(Option<(Key, Highlighted)>);

/// The overlay and mark layers with the highlight.
type Highlighted = (Arc<Vec<Segment>>, Arc<Vec<Mark>>);

/// What the picking adds to the layers.
pub(super) struct Layers<'a> {
    pub(super) layout: &'a [SetupLayout],
    pub(super) layout_revision: u64,
    pub(super) paths: &'a std::collections::HashMap<openspindle_ports::SetupId, PathCache>,
}

/// `overlays` and `marks` with the picking's highlight, memoised; the same `Arc`s while nothing
/// is picked.
pub(super) fn layers(
    input: &SceneInput<'_>,
    from: Layers<'_>,
    memo: &mut PickingMemo,
    overlays: Arc<Vec<Segment>>,
    marks: Arc<Vec<Mark>>,
) -> (Arc<Vec<Segment>>, Arc<Vec<Mark>>) {
    let Some(picking) = &input.picking else {
        memo.0 = None;
        return (overlays, marks);
    };
    let paths = from.paths.get(picking.mode.setup()).map(|cache| Arc::clone(&cache.data));
    let current = |key: &Key| {
        Arc::ptr_eq(&key.overlays, &overlays)
            && Arc::ptr_eq(&key.marks, &marks)
            && key.outline == arc_id(input.outline)
            && key.layout == from.layout_revision
            && match (&key.paths, &paths) {
                (Some(held), Some(now)) => Arc::ptr_eq(held, now),
                (None, None) => true,
                _ => false,
            }
            && key.input == *picking
    };
    if let Some((key, (lines, dots))) = &memo.0
        && current(key)
    {
        return (Arc::clone(lines), Arc::clone(dots));
    }
    let mut lines = overlays.as_ref().clone();
    let mut dots = marks.as_ref().clone();
    let outline = input.outline;
    if let Some(index) = outline.setups.iter().position(|plate| plate.id == *picking.mode.setup())
        && let (Some(plate), Some(placed)) = (outline.setups.get(index), from.layout.get(index))
    {
        match &picking.mode {
            PickMode::Edges { operation, key, .. } => {
                let chosen = plate
                    .operations
                    .iter()
                    .find(|item| item.id == *operation)
                    .and_then(|item| item.params.iter().find(|param| param.key == *key))
                    .map(|param| match &param.value {
                        ParamValue::Edges(edges) => edges.as_slice(),
                        _ => &[],
                    })
                    .unwrap_or(&[]);
                let hovered = picking.hover.and_then(|hover| hover.index);
                edge_lines(plate, input.sources, placed, chosen, hovered, &mut lines);
            }
            PickMode::Paths { operation, .. } => {
                let hovered =
                    picking.hover.and_then(|hover| hover.index).and_then(|i| usize::try_from(i).ok());
                let bounds = from
                    .paths
                    .get(&plate.id)
                    .and_then(|cache| cache.data.parts.iter().find(|parts| parts.operation == *operation))
                    .zip(hovered)
                    .and_then(|(parts, index)| parts.bounds.get(index));
                if let Some([min, max]) = bounds {
                    let lifted = placed.lifted();
                    let corner =
                        |x: f64, y: f64| lifted.transform_point3(glam::Vec3::new(x as f32, y as f32, 0.0));
                    let corners = [
                        corner(min[0], min[1]),
                        corner(max[0], min[1]),
                        corner(max[0], max[1]),
                        corner(min[0], max[1]),
                    ];
                    for (i, start) in corners.iter().enumerate() {
                        let end = corners[(i + 1) % corners.len()];
                        lines.push(Segment { start: *start, end, style: LineStyle::Selection, pick: None });
                    }
                }
            }
            PickMode::Datum { operation, .. } => {
                // What it probes now, and what a click would make it probe.
                let item = plate.operations.iter().find(|item| item.id == *operation);
                let chosen = item
                    .into_iter()
                    .flat_map(|item| &item.params)
                    .find(|param| param.key == ParamKey::OriginDatum)
                    .and_then(|param| match &param.value {
                        ParamValue::Choice(value) => Some(value),
                        _ => None,
                    })
                    .zip(item)
                    .and_then(|(value, item)| {
                        item.datum_targets.iter().find(|target| target.value == *value)
                    });
                let hovered = picking
                    .hover
                    .and_then(|hover| hover.index)
                    .zip(item)
                    .and_then(|(index, item)| item.datum_targets.get(usize::try_from(index).ok()?));
                for target in chosen.into_iter().chain(hovered) {
                    datum_mark(target, placed, &mut lines, &mut dots);
                }
            }
            // A relation's dots are marked over the view.
            PickMode::UsePoint { .. } | PickMode::ModelPoint { .. } => {}
            PickMode::Point { .. } | PickMode::Flow { .. } => {
                // A snapped pick is marked as a selected point at its target, over the view.
                if let Some(hover) = picking.hover.filter(|hover| hover.index.is_none()) {
                    dots.push(point_mark(placed.table_point(hover.point), true));
                }
            }
        }
    }
    let (lines, dots) = (Arc::new(lines), Arc::new(dots));
    let key = Key {
        overlays,
        marks,
        outline: arc_id(input.outline),
        layout: from.layout_revision,
        paths,
        input: picking.clone(),
    };
    memo.0 = Some((key, (Arc::clone(&lines), Arc::clone(&dots))));
    (lines, dots)
}

/// A corner a probing probes, marked as a selected point, or its edge, drawn as selected.
fn datum_mark(
    target: &DatumTargetOutline,
    placed: &SetupLayout,
    lines: &mut Vec<Segment>,
    dots: &mut Vec<Mark>,
) {
    match target.edge {
        Some([start, end]) => lines.push(Segment {
            start: placed.table_point(start),
            end: placed.table_point(end),
            style: LineStyle::Selection,
            pick: None,
        }),
        None => dots.push(point_mark(placed.table_point(target.position), true)),
    }
}

/// The traced edges of the setup shown in the view, and the one under the pointer.
fn edge_lines(
    plate: &SetupOutline,
    sources: &dyn SceneSources,
    placed: &SetupLayout,
    chosen: &[GeometryRef],
    hovered: Option<u32>,
    lines: &mut Vec<Segment>,
) {
    let visibility = sources.visibility();
    for (index, edge) in plate.edges().into_iter().enumerate() {
        let owner = &edge.edge.occurrence;
        let row = match plate.is_stock(owner) {
            true => visibility.stock,
            false => visibility.fixtures,
        };
        let shown = row != Visibility::Hide
            && (sources.hides_nothing() || !sources.hidden(&ItemRef::of_use(&plate.id, owner)));
        let picked = hovered.is_some_and(|hovered| usize::try_from(hovered).is_ok_and(|at| at == index));
        if shown && (picked || chosen.contains(&edge.edge)) {
            lines.push(Segment {
                start: placed.table_point(edge.start),
                end: placed.table_point(edge.end),
                style: LineStyle::Selection,
                pick: None,
            });
        }
    }
}
