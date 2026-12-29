//! An inspection's parameters, as stored for any machine, and the ranges a method gives them: a
//! straightness inspection measures one edge's straightness and angle, a rectangle a boss's or a
//! pocket's size, centre and squareness. Inspection never sets a work origin.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::is_coordinate;
use openspindle_reasons::{ParamKey, Reason};
use serde::{Deserialize, Serialize};

use crate::models::composition::{GeometryRef, NodeId, NodeRef};
use crate::models::geometry::box_edge;
use crate::probing::parameters::{
    PairReads, PairSpec, ParameterSpec, ParameterSpecs, Ranged, count_default, pair_defaults, pair_issues,
    spec_issues,
};
use crate::probing::placement::ProbePlacement;
use crate::probing::strategy::StrategyId;
use crate::setup::item_edges::validate_edge;

/// What an inspection measures, its strategy. Stored under the strategy's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InspectionStrategy {
    /// Points along one edge: its straightness and angle.
    Straightness,
    /// Each side of a boss or a pocket: its size, centre and squareness.
    RectangularFeature,
}

impl InspectionStrategy {
    /// The inspection strategy of an id; None for a strategy of another task.
    pub const fn of(id: StrategyId) -> Option<Self> {
        match id {
            StrategyId::Straightness => Some(Self::Straightness),
            StrategyId::RectangularFeature => Some(Self::RectangularFeature),
            _ => None,
        }
    }

    pub const fn id(self) -> StrategyId {
        match self {
            Self::Straightness => StrategyId::Straightness,
            Self::RectangularFeature => StrategyId::RectangularFeature,
        }
    }
}

/// What a rectangle measures: a boss, touched from outside, or a pocket, touched from inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RectangularFeatureKind {
    Boss,
    Pocket,
}

pub const RECTANGULAR_FEATURE_KINDS: [RectangularFeatureKind; 2] =
    [RectangularFeatureKind::Boss, RectangularFeatureKind::Pocket];

impl RectangularFeatureKind {
    /// As stored and as its choice names it: "boss".
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Boss => "boss",
            Self::Pocket => "pocket",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Boss => "Boss",
            Self::Pocket => "Pocket",
        }
    }
}

/// A side of the stock's top: its front (towards Y min), right, back and left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StockSide {
    Front,
    Right,
    Back,
    Left,
}

/// The sides of the stock's top, in the order round it.
pub const STOCK_SIDES: [StockSide; 4] =
    [StockSide::Front, StockSide::Right, StockSide::Back, StockSide::Left];

impl StockSide {
    /// As edges name it: "front".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Right => "right",
            Self::Back => "back",
            Self::Left => "left",
        }
    }
}

/// The top edge on a side of the stock, the occurrence `stock`: an edge of its box body (the stock is a
/// plain box).
pub fn stock_edge(stock: &NodeId, side: StockSide) -> GeometryRef {
    let entity = match side {
        StockSide::Front => box_edge(0, [false, false, true]),
        StockSide::Back => box_edge(0, [false, true, true]),
        StockSide::Left => box_edge(1, [false, false, true]),
        StockSide::Right => box_edge(1, [true, false, true]),
    };
    GeometryRef::new(&NodeRef::root(stock), entity)
}

/// The edge a straightness inspection measures: its own, else the front of the top of the setup's
/// stock, the occurrence `stock`; None without either.
pub fn measured_edge(params: &InspectionParams, stock: Option<&NodeId>) -> Option<GeometryRef> {
    params.edge.clone().or_else(|| Some(stock_edge(stock?, StockSide::Front)))
}

/// A method's inspection parameters on a machine (`ProbingMethod::parameters`), in form order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionSpecs {
    /// A straightness inspection's points along its edge.
    pub points: ParameterSpec,
    /// How far along its edge a straightness inspection's points spread, centred on the edge's
    /// middle.
    pub span: ParameterSpec,
    /// A rectangle's nominal size in X and in Y.
    pub size: PairSpec,
    /// A rectangle's points on each side: 2 measure squareness.
    pub points_per_side: ParameterSpec,
    /// How far below the top the sides are touched.
    pub depth: ParameterSpec,
    /// How far outside the edge a straightness inspection's touches start, and as far inside they
    /// search.
    pub approach: ParameterSpec,
    /// How far beyond its nominal sides a rectangle's touches start, and as far past them they
    /// search.
    pub overtravel: ParameterSpec,
    /// The fast touch's feed.
    pub feed: ParameterSpec,
    /// How far down the touch on the top searches.
    pub probe_travel: ParameterSpec,
    /// How far above the top the probe travels between touches.
    pub clearance: ParameterSpec,
    /// The tolerance a result passes within, when one is set.
    pub tolerance: ParameterSpec,
}

/// A machine's inspection that gives no ranges, as `specs_of` takes it.
impl Default for InspectionSpecs {
    fn default() -> Self {
        let empty = ParameterSpec::empty;
        Self {
            points: empty(ParamKey::InspectionPoints),
            span: empty(ParamKey::InspectionSpan),
            size: [empty(ParamKey::InspectionSizeX), empty(ParamKey::InspectionSizeY)],
            points_per_side: empty(ParamKey::InspectionPointsPerSide),
            depth: empty(ParamKey::InspectionDepth),
            approach: empty(ParamKey::InspectionApproach),
            overtravel: empty(ParamKey::InspectionOvertravel),
            feed: empty(ParamKey::InspectionFeed),
            probe_travel: empty(ParamKey::InspectionProbeTravel),
            clearance: empty(ParamKey::InspectionClearance),
            tolerance: empty(ParamKey::InspectionTolerance),
        }
    }
}

/// The inspection's numeric parameters' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectionValues {
    pub points: i64,
    pub span: f64,
    pub size: [f64; 2],
    pub points_per_side: i64,
    pub depth: f64,
    pub approach: f64,
    pub overtravel: f64,
    pub feed: f64,
    pub probe_travel: f64,
    pub clearance: f64,
    pub tolerance: f64,
}

/// Which of the inspection's numeric parameters a method reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionReads {
    pub points: bool,
    pub span: bool,
    pub size: PairReads,
    pub points_per_side: bool,
    pub depth: bool,
    pub approach: bool,
    pub overtravel: bool,
    pub feed: bool,
    pub probe_travel: bool,
    pub clearance: bool,
    pub tolerance: bool,
}

impl ParameterSpecs for InspectionSpecs {
    type Values = InspectionValues;
    type Reads = InspectionReads;

    fn defaults(&self) -> InspectionValues {
        InspectionValues {
            points: count_default(&self.points),
            span: self.span.default,
            size: pair_defaults(&self.size),
            points_per_side: count_default(&self.points_per_side),
            depth: self.depth.default,
            approach: self.approach.default,
            overtravel: self.overtravel.default,
            feed: self.feed.default,
            probe_travel: self.probe_travel.default,
            clearance: self.clearance.default,
            tolerance: self.tolerance.default,
        }
    }

    fn reads_all(&self) -> InspectionReads {
        InspectionReads {
            points: true,
            span: true,
            size: [true, true],
            points_per_side: true,
            depth: true,
            approach: true,
            overtravel: true,
            feed: true,
            probe_travel: true,
            clearance: true,
            tolerance: true,
        }
    }
}

/// The parameters a measure reads: a straightness inspection its points, span and approach, a
/// rectangle its size, points per side and overtravel; both the depth, feed and tolerance. A pocket
/// touches its walls at the height it starts, so it reads neither the top's search nor the
/// clearance above it, nor a depth below it.
pub fn inspection_fields(params: &InspectionParams) -> InspectionReads {
    let line = params.strategy == InspectionStrategy::Straightness;
    let pocket = !line && params.feature == RectangularFeatureKind::Pocket;
    InspectionReads {
        points: line,
        span: line,
        size: [!line, !line],
        points_per_side: !line,
        depth: !pocket,
        approach: line,
        overtravel: !line,
        feed: true,
        probe_travel: !pocket,
        clearance: !pocket,
        tolerance: true,
    }
}

/// The most points one inspection stores, a sanity bound; the method sets the usable range.
const STORED_POINTS_LIMIT: i64 = 1000;

/// A sanity bound for stored feeds, mm/min; the method sets the usable range.
const STORED_FEED_LIMIT: f64 = 100_000.0;

/// An inspection's parameters, as stored for any machine. Its method writes the NC from them at
/// compile time, within the ranges it gives them on the setup's machine (`Ranged`). Every measure
/// keeps every field; each reads those it needs (`inspection_fields`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InspectionParams {
    /// What it measures.
    pub strategy: InspectionStrategy,
    /// The edge a straightness inspection measures: a side of the stock's top, or one picked in the
    /// 3D view; None for the front of the top of the setup's stock (`measured_edge`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<GeometryRef>,
    /// What a rectangle measures.
    pub feature: RectangularFeatureKind,
    /// A straightness inspection's points along its edge.
    pub points: i64,
    /// How far along the edge a straightness inspection's points spread, centred on where it
    /// starts, mm.
    pub span: f64,
    /// A rectangle's nominal size in X and in Y, centred on where it starts, mm.
    pub size: [f64; 2],
    /// A rectangle's points on each side; 2 measure its squareness.
    pub points_per_side: i64,
    /// How far below the top, which the probe touches first, the sides are touched, mm.
    pub depth: f64,
    /// How far outside the edge a straightness inspection's touches start, and as far inside they
    /// search, mm.
    pub approach: f64,
    /// How far beyond a rectangle's nominal sides its touches start, and as far past them they
    /// search, mm.
    pub overtravel: f64,
    /// The fast touch's feed, mm/min; the slow one is the machine's.
    pub feed: f64,
    /// How far down the touch on the top searches, mm.
    pub probe_travel: f64,
    /// How far above the top the probe travels between touches, mm.
    pub clearance: f64,
    /// What a result passes within, mm; absent, it shows no Pass or Fail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Where it starts: over the top beside a straightness inspection's edge, over a rectangle's
    /// centre (in a pocket, at its height).
    pub placement: ProbePlacement,
}

/// A stored length of zero or more within the coordinate limit.
fn stored_extent_issue(value: f64) -> Option<String> {
    (!(value >= 0.0 && is_coordinate(value))).then(|| "Expected a length of 0 to 10000 mm.".to_owned())
}

/// A stored count of 1 or more.
fn stored_points_issue(value: i64) -> Option<String> {
    (!(1..=STORED_POINTS_LIMIT).contains(&value)).then(|| "Expected 1 to 1000 points.".to_owned())
}

impl InspectionParams {
    /// Its numeric parameters' values, a tolerance of 0 where it has none.
    pub fn values(&self) -> InspectionValues {
        InspectionValues {
            points: self.points,
            span: self.span,
            size: self.size,
            points_per_side: self.points_per_side,
            depth: self.depth,
            approach: self.approach,
            overtravel: self.overtravel,
            feed: self.feed,
            probe_travel: self.probe_travel,
            clearance: self.clearance,
            tolerance: self.tolerance.unwrap_or(0.0),
        }
    }

    /// Every reason the stored parameters are invalid, in field order. Settings that measure
    /// nothing useful, such as fewer than 3 points, are the task's rules (`inspection_rules`).
    pub fn issues(&self) -> Vec<String> {
        let mut issues = vec![];
        issues.extend(self.edge.as_ref().and_then(|edge| validate_edge(edge).err()).map(|invalid| invalid.0));
        issues.extend(stored_points_issue(self.points));
        issues.extend(stored_extent_issue(self.span));
        issues.extend(self.size.iter().filter_map(|value| stored_extent_issue(*value)));
        issues.extend(stored_points_issue(self.points_per_side));
        issues.extend(
            [self.depth, self.approach, self.overtravel, self.probe_travel, self.clearance]
                .into_iter()
                .filter_map(stored_extent_issue),
        );
        if !(self.feed > 0.0 && self.feed <= STORED_FEED_LIMIT) {
            issues.push("Use a feed above 0, at most 100000 mm/min.".to_owned());
        }
        issues.extend(self.tolerance.and_then(stored_extent_issue));
        issues.extend(self.placement.issues());
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

impl Ranged for InspectionParams {
    type Specs = InspectionSpecs;

    /// The fields its measure reads held to their ranges (`inspection_fields`), the others to
    /// what they store.
    fn ranged_issues(&self, specs: &InspectionSpecs) -> Vec<Reason> {
        let reads = inspection_fields(self);
        let mut issues: Vec<Reason> = self
            .edge
            .as_ref()
            .and_then(|edge| validate_edge(edge).err())
            .map(|invalid| invalid.0.into())
            .into_iter()
            .collect();
        let mut ranged = |read: bool, spec: &ParameterSpec, value: f64| {
            if read {
                issues.extend(spec_issues(spec, value).into_iter().map(Reason::from));
            }
        };
        ranged(reads.points, &specs.points, self.points as f64);
        ranged(reads.span, &specs.span, self.span);
        ranged(reads.points_per_side, &specs.points_per_side, self.points_per_side as f64);
        ranged(reads.depth, &specs.depth, self.depth);
        ranged(reads.approach, &specs.approach, self.approach);
        ranged(reads.overtravel, &specs.overtravel, self.overtravel);
        ranged(reads.feed, &specs.feed, self.feed);
        ranged(reads.probe_travel, &specs.probe_travel, self.probe_travel);
        ranged(reads.clearance, &specs.clearance, self.clearance);
        if let Some(tolerance) = self.tolerance {
            ranged(reads.tolerance, &specs.tolerance, tolerance);
        }
        if reads.size[0] || reads.size[1] {
            issues.extend(pair_issues(&specs.size, self.size).into_iter().map(Reason::from));
        }
        issues.extend(self.placement.issues().into_iter().map(Reason::from));
        issues
    }
}
