//! What an inspection touches and what blocks generating its NC: its touches as individual moves
//! from where it starts (`inspection_run`), which a played file and a streamed run both make, a
//! new inspection fitted to its setup, and the plan its NC is written from.

use serde::{Deserialize, Serialize};

use crate::compile::toolpath_bounds::SetupMachining;
use crate::diagnostics::Issue;
use crate::geometry::frame::XY;
use crate::geometry::rect::Rect;
use crate::models::composition::GeometryRef;
use crate::primitives::Point3;
use crate::probing::parameters::{defaults_of, ranged_issues};
use crate::probing::placement::{
    PlacementContext, PlacementFailure, ProbePlacement, ProbeStart, anchor_placement_at, placement_anchors,
    placement_height, resolve_placement,
};
use crate::probing::strategy::{StrategyId, TouchMotion};
use crate::setup::item_edges::{ItemEdge, item_edges};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::round_millimetres;

use super::params::{
    InspectionParams, InspectionSpecs, InspectionStrategy, InspectionValues, RectangularFeatureKind,
    measured_edge,
};

/// One touch of an inspection: where it starts, which way and how far it searches, and its fast
/// and slow feeds and the back-off between them. It touches fast, backs off, then touches again
/// slowly at most 1 mm past the back-off; the slow touch's contact counts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionTouch {
    /// Where it starts, mm: X and Y from where the inspection starts, Z from the top it touched
    /// there first (from the height it starts at, for a pocket, which touches no top).
    pub start: Point3,
    /// Which way it searches, a unit vector.
    pub direction: Point3,
    /// How far it searches at most, mm.
    pub distance: f64,
    pub fast_feed: f64,
    pub slow_feed: f64,
    pub back_off: f64,
    /// The feed it comes down to its start's depth at, from the travel height: the machine's
    /// approach feed where it sets one, else the inspection's own feed (`TouchMotion`).
    pub approach_feed: f64,
}

/// An inspection's touches, in the order they run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionRun {
    /// Straight down from where the probe starts, finding the top the sides are touched below;
    /// None for a pocket, whose walls are touched at the height it starts. Its start is where
    /// the probe is.
    pub top: Option<InspectionTouch>,
    /// The touches against the sides, in the frame of `InspectionTouch::start`.
    pub sides: Vec<InspectionTouch>,
    /// The Z the probe travels at between side touches, in the same frame.
    pub travel_z: f64,
}

impl InspectionRun {
    /// Every touch as its own move, in order: the top's first where there is one. A streamed run
    /// sends them one by one.
    pub fn moves(&self) -> Vec<InspectionTouch> {
        self.top.iter().copied().chain(self.sides.iter().copied()).collect()
    }
}

/// The outward normal of an edge running along `along`: to its right.
pub fn outward([x, y]: [f64; 2]) -> [f64; 2] {
    [y, -x]
}

/// Where the setup puts an edge; None where its item is not on the setup.
pub fn inspected_edge(plate: &Setup, edge: &GeometryRef) -> Option<ItemEdge> {
    item_edges(plate).into_iter().find(|item| item.r#ref == *edge)
}

/// The direction an edge runs in on the setup, from its start to its end (its top is to its
/// left, its outward side to its right); None where the setup does not have the edge.
pub fn edge_along(plate: &Setup, edge: &GeometryRef) -> Option<[f64; 2]> {
    let item = inspected_edge(plate, edge)?;
    let [dx, dy] = [item.end[0] - item.start[0], item.end[1] - item.start[1]];
    let length = dx.hypot(dy);
    if length > f64::EPSILON { Some([dx / length, dy / length]) } else { None }
}

/// The point over an edge's top `approach` in from its middle, on the bed: where a straightness
/// inspection starts.
pub fn straightness_start(edge: &ItemEdge, approach: f64) -> XY {
    let middle = [(edge.start[0] + edge.end[0]) / 2.0, (edge.start[1] + edge.end[1]) / 2.0];
    let [dx, dy] = [edge.end[0] - edge.start[0], edge.end[1] - edge.start[1]];
    let length = dx.hypot(dy).max(f64::EPSILON);
    let [nx, ny] = outward([dx / length, dy / length]);
    [round_millimetres(middle[0] - nx * approach), round_millimetres(middle[1] - ny * approach)]
}

/// A touch of `values` with the machine's slow feed and back-off.
fn touch(
    start: Point3,
    direction: Point3,
    distance: f64,
    values: &InspectionValues,
    motion: &TouchMotion,
) -> InspectionTouch {
    InspectionTouch {
        start,
        direction,
        distance,
        fast_feed: values.feed,
        slow_feed: motion.slow_feed,
        back_off: motion.back_off,
        approach_feed: motion.approach_feed.unwrap_or(values.feed),
    }
}

/// Offsets along a line of `count` points spread over `span`, centred on 0.
fn spread(count: i64, span: f64) -> Vec<f64> {
    match count {
        ..=0 => vec![],
        1 => vec![0.0],
        _ => (0..count).map(|index| -span / 2.0 + span * index as f64 / (count - 1) as f64).collect(),
    }
}

/// The straightness inspection's side touches: its points spread along the edge (`along`) around
/// where it starts, each from `approach` outside the edge back towards it, as far again inside,
/// `depth` below the top.
fn line_touches(values: &InspectionValues, along: [f64; 2], motion: &TouchMotion) -> Vec<InspectionTouch> {
    let [nx, ny] = outward(along);
    // The start is `approach` inside the edge, so each touch starts twice that outside it.
    let out = 2.0 * values.approach;
    spread(values.points, values.span)
        .into_iter()
        .map(|offset| {
            let start = [along[0] * offset + nx * out, along[1] * offset + ny * out, -values.depth];
            touch(start, [-nx, -ny, 0.0], out, values, motion)
        })
        .collect()
}

/// The rectangle's side touches: on each side (−X, +X, −Y, +Y) one point in its middle, or two a
/// quarter of the other size either way; a boss's from `overtravel` outside its nominal side
/// back inwards, a pocket's from as far inside outwards, each searching twice the overtravel.
fn rectangle_touches(
    values: &InspectionValues,
    feature: RectangularFeatureKind,
    motion: &TouchMotion,
) -> Vec<InspectionTouch> {
    let boss = feature == RectangularFeatureKind::Boss;
    let z = if boss { -values.depth } else { 0.0 };
    let reach = 2.0 * values.overtravel;
    let sides: [([f64; 2], usize); 4] =
        [([-1.0, 0.0], 0), ([1.0, 0.0], 0), ([0.0, -1.0], 1), ([0.0, 1.0], 1)];
    let mut touches = vec![];
    for (normal, axis) in sides {
        let other = 1 - axis;
        let half = values.size[axis] / 2.0;
        let from = if boss { half + values.overtravel } else { half - values.overtravel };
        let offsets = match values.points_per_side {
            ..=1 => vec![0.0],
            _ => vec![-values.size[other] / 4.0, values.size[other] / 4.0],
        };
        let direction = if boss { [-normal[0], -normal[1], 0.0] } else { [normal[0], normal[1], 0.0] };
        for offset in offsets {
            let mut start = [normal[0] * from, normal[1] * from, z];
            start[other] = offset;
            touches.push(touch(start, direction, reach, values, motion));
        }
    }
    touches
}

/// An inspection's touches as individual moves from where it starts (`InspectionRun`): a touch down
/// on the top there, then its side touches, travelling `clearance` above the top between them; a
/// pocket touches no top and travels at the height it starts. `along` is the direction a
/// straightness inspection's edge runs in on the setup (`edge_along`); only a straightness
/// inspection reads it, and None for one is a run without its edge. The machine's motion gives the
/// slow feed and the back-off.
pub fn inspection_run(
    params: &InspectionParams,
    along: Option<[f64; 2]>,
    motion: &TouchMotion,
) -> Option<InspectionRun> {
    let values = params.values();
    let pocket = params.strategy == InspectionStrategy::RectangularFeature
        && params.feature == RectangularFeatureKind::Pocket;
    let sides = match params.strategy {
        InspectionStrategy::Straightness => line_touches(&values, along?, motion),
        InspectionStrategy::RectangularFeature => rectangle_touches(&values, params.feature, motion),
    };
    let top =
        (!pocket).then(|| touch([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], values.probe_travel, &values, motion));
    Some(InspectionRun { top, sides, travel_z: if pocket { 0.0 } else { values.clearance } })
}

/// Where a run's touches start and search to around its start, in X and Y.
pub fn run_footprint(run: &InspectionRun) -> Rect {
    let mut min = [0.0_f64, 0.0_f64];
    let mut max = [0.0_f64, 0.0_f64];
    for touch in &run.sides {
        let end = [
            touch.start[0] + touch.direction[0] * touch.distance,
            touch.start[1] + touch.direction[1] * touch.distance,
        ];
        for point in [[touch.start[0], touch.start[1]], end] {
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
    }
    Rect { min, max }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InspectionIssueCode {
    // Parameters
    InvalidParameters,
    // A straightness inspection's edge on the setup
    EdgeMissing,
    // Anchor placement against the setup's anchors
    AnchorSnapshotMissing,
    AnchorUnavailable,
    AnchorPointOutOfRange,
}

impl InspectionIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParameters => "invalid-parameters",
            Self::EdgeMissing => "inspection-edge-missing",
            Self::AnchorSnapshotMissing => "anchor-snapshot-missing",
            Self::AnchorUnavailable => "anchor-unavailable",
            Self::AnchorPointOutOfRange => "anchor-point-out-of-range",
        }
    }
}

impl From<InspectionIssueCode> for String {
    fn from(code: InspectionIssueCode) -> Self {
        code.as_str().to_owned()
    }
}

/// What a straightness inspection without its edge on the setup says.
const EDGE_MISSING: &str =
    "The edge this straightness inspection measures is not on the setup: choose another edge.";

/// What blocks generating an inspection's NC; the compiler reports it.
pub type InspectionIssue = Issue<InspectionIssueCode>;

/// A planned inspection: its parameters, checked, where it starts, the work Z it comes down to
/// there first (None where its placement has no height), and its touches.
#[derive(Debug, Clone, PartialEq)]
pub struct InspectionPlan {
    pub params: InspectionParams,
    pub start: ProbeStart,
    pub height: Option<f64>,
    pub run: InspectionRun,
}

/// Everything that prevents generating NC: the parameters its measure reads, within the ranges
/// of the machine's method (`specs`), then the anchored start with all its touches in range.
pub fn plan_inspection(
    params: &InspectionParams,
    plate: &PlacementContext<'_>,
    specs: &InspectionSpecs,
    along: Option<[f64; 2]>,
    motion: &TouchMotion,
) -> Result<InspectionPlan, Vec<InspectionIssue>> {
    let issues = ranged_issues(params, specs);
    if !issues.is_empty() {
        return Err(issues
            .into_iter()
            .map(|message| Issue::error(InspectionIssueCode::InvalidParameters, message))
            .collect());
    }
    let Some(run) = inspection_run(params, along, motion) else {
        return Err(vec![Issue::error(InspectionIssueCode::EdgeMissing, EDGE_MISSING)]);
    };
    let height =
        placement_height(&params.placement).map(|on_table| round_millimetres(on_table - plate.work_origin_z));
    let start = resolve_placement(&params.placement, plate, Some(run_footprint(&run)))
        .map_err(|failure| vec![placement_issue(failure)])?;
    Ok(InspectionPlan { params: params.clone(), start, height, run })
}

fn placement_issue(failure: PlacementFailure) -> InspectionIssue {
    match failure {
        PlacementFailure::AnchorSnapshotMissing => {
            Issue::error(InspectionIssueCode::AnchorSnapshotMissing, "This setup's machine has no anchors.")
        }
        PlacementFailure::AnchorUnavailable => {
            Issue::error(InspectionIssueCode::AnchorUnavailable, "The selected probe anchor is unavailable.")
        }
        PlacementFailure::OutOfRange => Issue::error(
            InspectionIssueCode::AnchorPointOutOfRange,
            "The inspection's touches exceed the supported coordinate range.",
        ),
    }
}

/// The parameters measuring another edge, started `approach` in from its middle where the setup
/// has it and anchors to start from.
pub fn with_edge(params: &InspectionParams, plate: &Setup, edge: &GeometryRef) -> InspectionParams {
    let placement = inspected_edge(plate, edge)
        .and_then(|item| {
            anchor_placement_at(
                straightness_start(&item, params.approach),
                &placement_anchors(plate),
                &params.placement,
                None,
            )
        })
        .map_or_else(|| params.placement.clone(), ProbePlacement::Anchor);
    InspectionParams { edge: Some(edge.clone()), placement, ..params.clone() }
}

/// A new inspection's parameters for a setup: the method's defaults, measuring the stock's front
/// edge or the stock as a boss, started over it from a stored anchor; without anchors or stock,
/// from the probe position. A straightness inspection spreads its points over the edge, short of
/// its ends.
pub fn setup_inspection_params(
    plate: &Setup,
    specs: &InspectionSpecs,
    _machining: &SetupMachining<'_>,
    strategy: StrategyId,
) -> InspectionParams {
    let values = defaults_of(specs);
    let measure = InspectionStrategy::of(strategy).unwrap_or(InspectionStrategy::Straightness);
    let mut params = InspectionParams {
        strategy: measure,
        edge: None,
        feature: RectangularFeatureKind::Boss,
        points: values.points,
        span: values.span,
        size: values.size,
        points_per_side: values.points_per_side,
        depth: values.depth,
        approach: values.approach,
        overtravel: values.overtravel,
        feed: values.feed,
        probe_travel: values.probe_travel,
        clearance: values.clearance,
        tolerance: None,
        placement: ProbePlacement::probe_position(),
    };
    let Some(stock) = plate.stock_box() else { return params };
    match measure {
        InspectionStrategy::Straightness => {
            let Some(edge) = measured_edge(&params, plate.assembly.stock.as_ref()) else { return params };
            if let Some(item) = inspected_edge(plate, &edge) {
                let length = (item.end[0] - item.start[0]).hypot(item.end[1] - item.start[1]);
                let usable = (length - 2.0 * params.approach).max(0.0);
                params.span = round_millimetres(params.span.min(usable));
            }
            with_edge(&params, plate, &edge)
        }
        InspectionStrategy::RectangularFeature => {
            let [x, y, _] = stock.min;
            let [width, depth, _] = stock.size();
            params.size = [width, depth];
            let middle = [round_millimetres(x + width / 2.0), round_millimetres(y + depth / 2.0)];
            match anchor_placement_at(middle, &placement_anchors(plate), &params.placement, None) {
                Some(placement) => {
                    InspectionParams { placement: ProbePlacement::Anchor(placement), ..params }
                }
                None => params,
            }
        }
    }
}
