//! A probing operation started at, or tracing, what is picked on its setup in the 3D view

use crate::models::composition::GeometryRef;
use crate::operations::operation::{ProbingSource, ProbingSourceOf};
use crate::primitives::{Point3, to_micrometre};
use crate::probing::placement::{AnchorPlacement, ProbePlacement, anchor_placement_at, placement_anchors};
use crate::probing::tasks::grid::params::GridParams;
use crate::probing::tasks::inspection::params::{InspectionParams, RectangularFeatureKind};
use crate::probing::tasks::inspection::plan::with_edge;
use crate::probing::tasks::origin::params::{OriginParams, OriginStrategy, with_corner};
use crate::probing::tasks::origin::plan::origin_start_offset;
use crate::probing::tasks::outline::params::{OUTLINE_EDGE_LIMIT, OutlineTarget, outline_target};
use crate::probing::tasks::single_surface::params::SingleSurfaceParams;
use crate::setup::setup::Setup;
use crate::setup::snap_points::{SnapPoint, SnapPointKind};
use openspindle_nc::numbers::round_millimetres;

/// Whether a target is the kind of corner a routine finds (their names are the same).
fn finds(kind: SnapPointKind, routine: OriginStrategy) -> bool {
    matches!(
        (kind, routine),
        (SnapPointKind::OutsideCorner, OriginStrategy::OutsideCorner)
            | (SnapPointKind::InsideCorner, OriginStrategy::InsideCorner)
    )
}

/// A corner routine finding the corner a picked target is, as its routine names corners: an
/// outside corner's target for an outside corner, an inside corner's for an inside corner. Other
/// targets, and other routines, leave the corner as it is.
fn with_target_corner(params: &OriginParams, plate: &Setup, target: Option<&SnapPoint>) -> OriginParams {
    match target {
        Some(SnapPoint { corner: Some(corner), kind, .. }) if finds(*kind, params.strategy) => {
            with_corner(params, plate, *corner)
        }
        _ => params.clone(),
    }
}

/// The height a placement says, of either kind.
fn height_of(placement: &ProbePlacement) -> Option<f64> {
    match placement {
        ProbePlacement::ProbePosition(placement) => placement.height,
        ProbePlacement::Anchor(placement) => placement.height,
    }
}

/// A probing operation started at a point picked on its setup's bed (its X and Y; Z is not read):
/// a touch-off touches there, a grid starts its grid there, and 3D probing starts where its
/// routine is best started from what it finds there (`origin_start_offset`: half the distances
/// in from an outside corner, beyond both walls of an inside corner). A corner routine picked on
/// a corner target of its kind (`snap_points`) finds that corner, from there. The start is
/// anchored, from the operation's anchor or else the first (Anchor 1 on the Z1), and has no
/// height: the probe stays at the clearance it travels at, and the routine searches down for what
/// is there, whatever work Z is. A pocket's centring, which touches no top, starts at a height:
/// picked on a hole or slot target, its depth below the target's top, to the micrometre; picked
/// elsewhere, the height it has. None for an outline, which starts nowhere, or a setup without
/// anchors.
pub fn with_picked_start(
    source: &ProbingSource,
    plate: &Setup,
    point: Point3,
    target: Option<&SnapPoint>,
) -> Option<ProbingSource> {
    let [x, y, _] = point;
    let (current, offset) = match source {
        ProbingSource::Outline(_) => return None,
        ProbingSource::Grid(source) => (&source.params.placement, [0.0, 0.0]),
        ProbingSource::SingleSurface(source) => (&source.params.placement, [0.0, 0.0]),
        ProbingSource::Inspection(source) => (&source.params.placement, [0.0, 0.0]),
        ProbingSource::Origin(source) => {
            let origin = with_target_corner(&source.params, plate, target);
            (&source.params.placement, origin_start_offset(origin.strategy, origin.corner, origin.distance))
        }
    };
    let [dx, dy] = offset;
    let placement = anchor_placement_at(
        [round_millimetres(x + dx), round_millimetres(y + dy)],
        &placement_anchors(plate),
        current,
        None,
    )?;
    let height = match source {
        ProbingSource::Origin(source) if source.params.strategy == OriginStrategy::PocketCenter => {
            match target {
                // Down into the hole or slot, where its walls are, as far as its sides are touched.
                Some(target) if target.kind == SnapPointKind::Hole => {
                    Some(to_micrometre(target.position[2] - source.params.depth))
                }
                _ => height_of(current),
            }
        }
        // A rectangle picked on a hole or slot measures it as a pocket, from its depth below the
        // rim; one picked elsewhere keeps the height it has.
        ProbingSource::Inspection(source) => match target {
            Some(target) if target.kind == SnapPointKind::Hole => {
                Some(to_micrometre(target.position[2] - source.params.depth))
            }
            _ => height_of(current),
        },
        _ => None,
    };
    let started = ProbePlacement::Anchor(AnchorPlacement { height, ..placement });
    Some(match source {
        ProbingSource::Outline(_) => return None,
        ProbingSource::Grid(source) => ProbingSource::Grid(ProbingSourceOf {
            params: GridParams { placement: started, ..source.params.clone() },
            ..source.clone()
        }),
        ProbingSource::SingleSurface(source) => ProbingSource::SingleSurface(ProbingSourceOf {
            params: SingleSurfaceParams { placement: started, ..source.params.clone() },
            ..source.clone()
        }),
        ProbingSource::Origin(source) => ProbingSource::Origin(ProbingSourceOf {
            params: OriginParams { placement: started, ..with_target_corner(&source.params, plate, target) },
            ..source.clone()
        }),
        ProbingSource::Inspection(source) => {
            let feature = match target {
                Some(target) if target.kind == SnapPointKind::Hole => RectangularFeatureKind::Pocket,
                Some(_) => RectangularFeatureKind::Boss,
                None => source.params.feature,
            };
            ProbingSource::Inspection(ProbingSourceOf {
                params: InspectionParams { placement: started, feature, ..source.params.clone() },
                ..source.clone()
            })
        }
    })
}

/// An outline tracing a picked edge too, or no longer when it traced it; None for another
/// operation, or one that traces as many edges as it can.
pub fn with_picked_edge(source: &ProbingSource, edge: &GeometryRef) -> Option<ProbingSource> {
    let ProbingSource::Outline(outline) = source else { return None };
    with_traced_edge(outline, edge)
}

/// A straightness inspection measuring a picked edge (a face picked in the 3D view), started
/// `approach` in from its middle (`with_edge`); None for another operation.
pub fn with_inspected_edge(
    source: &ProbingSource,
    plate: &Setup,
    edge: &GeometryRef,
) -> Option<ProbingSource> {
    let ProbingSource::Inspection(inspection) = source else { return None };
    let mut next = inspection.clone();
    next.params = with_edge(&inspection.params, plate, edge);
    Some(ProbingSource::Inspection(next))
}

fn with_traced_edge(
    outline: &ProbingSourceOf<crate::probing::tasks::outline::params::OutlineParams>,
    edge: &GeometryRef,
) -> Option<ProbingSource> {
    let edges = match outline_target(&outline.params) {
        OutlineTarget::Edges { edges } => edges,
        OutlineTarget::Toolpath {} => vec![],
    };
    let traced = edges.contains(edge);
    if !traced && edges.len() >= OUTLINE_EDGE_LIMIT {
        return None;
    }
    let edges = if traced {
        edges.into_iter().filter(|item| *item != *edge).collect()
    } else {
        let mut edges = edges;
        edges.push(edge.clone());
        edges
    };
    let mut outline = outline.clone();
    outline.params.target = Some(OutlineTarget::Edges { edges });
    Some(ProbingSource::Outline(outline))
}
