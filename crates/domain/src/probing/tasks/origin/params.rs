//! A built-in 3D probing operation's parameters, as stored for any machine, its routines,
//! corners and axes, and the ranges a method gives them.

use openspindle_machine_contract::Invalid;
use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::geometry::frame::Vec2;
use crate::models::composition::{GeometryRef, NodeId};
use crate::probing::datum::{OTHER_CORNER, box_corner, datum_at_corner, datum_issue, on_stock, stock_corner};
use crate::probing::parameters::{
    PairReads, PairSpec, ParameterSpec, ParameterSpecs, Ranged, is_override_wcs_on, override_wcs_on,
    pair_defaults, pair_issues, ranged_issues, spec_issues, stored_length_issue,
};
use crate::probing::placement::ProbePlacement;
use crate::probing::strategy::StrategyId;
use crate::setup::setup::Setup;

/// What a 3D probing operation finds, its strategy: a corner of the stock (outside) or of a
/// pocket (inside), or the centre of a pocket or of a boss such as the stock itself. Stored under
/// the strategy's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OriginStrategy {
    OutsideCorner,
    InsideCorner,
    PocketCenter,
    BossCenter,
}

impl OriginStrategy {
    /// The origin strategy of an id; None for a strategy of another task.
    pub const fn of(id: StrategyId) -> Option<Self> {
        match id {
            StrategyId::OutsideCorner => Some(Self::OutsideCorner),
            StrategyId::InsideCorner => Some(Self::InsideCorner),
            StrategyId::PocketCenter => Some(Self::PocketCenter),
            StrategyId::BossCenter => Some(Self::BossCenter),
            _ => None,
        }
    }

    pub const fn id(self) -> StrategyId {
        match self {
            Self::OutsideCorner => StrategyId::OutsideCorner,
            Self::InsideCorner => StrategyId::InsideCorner,
            Self::PocketCenter => StrategyId::PocketCenter,
            Self::BossCenter => StrategyId::BossCenter,
        }
    }
}

/// A corner as seen from the front of the machine: front is −Y, left is −X.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Probe3dCorner {
    FrontLeft,
    FrontRight,
    BackLeft,
    BackRight,
}

pub const PROBE_3D_CORNERS: [Probe3dCorner; 4] =
    [Probe3dCorner::FrontLeft, Probe3dCorner::FrontRight, Probe3dCorner::BackLeft, Probe3dCorner::BackRight];

pub const PROBE_3D_CORNER_LABELS: [(Probe3dCorner, &str); 4] = [
    (Probe3dCorner::FrontLeft, "Front Left"),
    (Probe3dCorner::FrontRight, "Front Right"),
    (Probe3dCorner::BackLeft, "Back Left"),
    (Probe3dCorner::BackRight, "Back Right"),
];

impl Probe3dCorner {
    /// Its label (`PROBE_3D_CORNER_LABELS`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::FrontLeft => "Front Left",
            Self::FrontRight => "Front Right",
            Self::BackLeft => "Back Left",
            Self::BackRight => "Back Right",
        }
    }
}

/// The axes a centre routine centres: both, or X or Y alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Probe3dAxes {
    Xy,
    X,
    Y,
}

pub const PROBE_3D_AXES: [Probe3dAxes; 3] = [Probe3dAxes::Xy, Probe3dAxes::X, Probe3dAxes::Y];

pub const PROBE_3D_AXES_LABELS: [(Probe3dAxes, &str); 3] =
    [(Probe3dAxes::Xy, "X and Y"), (Probe3dAxes::X, "X Only"), (Probe3dAxes::Y, "Y Only")];

impl Probe3dAxes {
    /// Its label (`PROBE_3D_AXES_LABELS`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xy => "X and Y",
            Self::X => "X Only",
            Self::Y => "Y Only",
        }
    }
}

/// The routine's numeric parameters, in form order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OriginField {
    Distance,
    Depth,
}

/// A method's 3D probing parameters on a machine (`ProbingMethod::parameters`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginSpecs {
    pub distance: PairSpec,
    pub depth: ParameterSpec,
}

/// The routine's numeric parameters' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OriginValues {
    pub distance: [f64; 2],
    pub depth: f64,
}

/// Which of its numeric parameters a routine reads, and of the distance, in which axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginFields {
    pub distance: PairReads,
    pub depth: bool,
}

impl ParameterSpecs for OriginSpecs {
    type Values = OriginValues;
    type Reads = OriginFields;

    fn defaults(&self) -> OriginValues {
        OriginValues { distance: pair_defaults(&self.distance), depth: self.depth.default }
    }

    fn reads_all(&self) -> OriginFields {
        OriginFields { distance: [true, true], depth: true }
    }
}

/// A built-in 3D probing operation, as stored for any machine. Its NC is derived from these
/// parameters at compile time, within the ranges of its method (`origin_params_issues`), and from
/// the ball of the probe it selects. Every routine keeps every field; each reads those it needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OriginParams {
    /// What it finds.
    pub strategy: OriginStrategy,
    /// The corner an outside or inside corner routine finds.
    pub corner: Probe3dCorner,
    /// What an outside corner routine probes: a corner (a vertex) or an upright edge of the body
    /// of a node of the setup, whose position the work offset it finds is. None is the stock's top
    /// corner at `corner` (`probe_datum`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<GeometryRef>,
    /// The axes a centre routine centres.
    pub axes: Probe3dAxes,
    /// How far the probe moves out from where it starts before it comes down beside a side and
    /// touches back (corners and bosses), or searches for each wall (pockets), in X and in Y, mm.
    pub distance: [f64; 2],
    /// How far below the probed top the sides are touched (corners and bosses), mm; for a pocket
    /// picked on a hole or slot, how far below its rim the probe starts (`with_picked_start`).
    pub depth: f64,
    /// Where the routine starts: the probe position, or a stored anchor plus an offset, and the
    /// height on the bed the probe comes down to first, if any; a machine whose pocket routine
    /// touches the walls where it starts needs it for a pocket's centring.
    pub placement: ProbePlacement,
    /// Override WCS: whether what it finds is written to the machine's work offset (the active
    /// work coordinate system, normally G54). Off, it only measures it, against the setup's
    /// planned origin. A method that always writes it (`ProbingMethod::forces_work_offset`)
    /// does so whatever this says. Left out, on, as projects before it probed.
    #[serde(default = "override_wcs_on", skip_serializing_if = "is_override_wcs_on")]
    pub override_wcs: bool,
}

impl OriginParams {
    /// Every reason the stored parameters are invalid, in field order.
    pub fn issues(&self) -> Vec<String> {
        let mut issues: Vec<String> =
            self.distance.iter().filter_map(|value| stored_length_issue(*value)).collect();
        issues.extend(stored_length_issue(self.depth));
        issues.extend(self.datum_issues());
        issues.extend(self.placement.issues());
        issues
    }

    /// Why the stored datum does not fit the routine: not a feature it finds, or for the
    /// stock (a plain box, the bed's way round) another corner of its box than the one it finds.
    fn datum_issues(&self) -> Option<String> {
        let datum = self.datum.as_ref()?;
        if let Err(invalid) = datum.validate() {
            return Some(invalid.0);
        }
        if self.strategy != OriginStrategy::OutsideCorner {
            return None;
        }
        datum_issue(self.strategy, datum).map(str::to_owned)
    }

    /// Why they do not hold together on a setup whose stock is the occurrence `stock`: a datum on the
    /// stock at another corner than the one they find.
    pub fn setup_issue(&self, stock: Option<&NodeId>) -> Option<&'static str> {
        let datum = self.datum.as_ref()?;
        let other = self.strategy == OriginStrategy::OutsideCorner
            && on_stock(datum, stock)
            && box_corner(&datum.entity) != Some(self.corner);
        other.then_some(OTHER_CORNER)
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

impl Ranged for OriginParams {
    type Specs = OriginSpecs;

    fn ranged_issues(&self, specs: &OriginSpecs) -> Vec<Reason> {
        let mut issues = pair_issues(&specs.distance, self.distance);
        issues.extend(spec_issues(&specs.depth, self.depth));
        let stored = self.datum_issues().into_iter().chain(self.placement.issues());
        issues.into_iter().map(Reason::from).chain(stored.map(Reason::from)).collect()
    }
}

/// The parameters within the ranges of a method, as its form and its NC take them: every reason
/// they are not.
pub fn origin_params_issues(params: &OriginParams, parameters: &OriginSpecs) -> Vec<Reason> {
    ranged_issues(params, parameters)
}

/// A new operation's parameters for `strategy`, at the front left, with the method's defaults.
pub fn default_origin_params(strategy: OriginStrategy, parameters: &OriginSpecs) -> OriginParams {
    let OriginValues { distance, depth } = parameters.defaults();
    OriginParams {
        strategy,
        corner: Probe3dCorner::FrontLeft,
        datum: None,
        axes: Probe3dAxes::Xy,
        distance,
        depth,
        placement: ProbePlacement::probe_position(),
        override_wcs: true,
    }
}

/// What an outside corner routine probes: its datum, else the top corner at its corner of
/// the setup's stock, the occurrence `stock`. None for the other routines, and without either.
pub fn probe_datum(params: &OriginParams, stock: Option<&NodeId>) -> Option<GeometryRef> {
    if params.strategy != OriginStrategy::OutsideCorner {
        return None;
    }
    params.datum.clone().or_else(|| Some(stock_corner(stock?, params.corner)))
}

/// The parameters finding `corner`, their datum moved to the same kind of feature of its node
/// at that corner of the setup's table (`datum_at_corner`); as it is on a machine no machine definition has.
pub fn with_corner(params: &OriginParams, plate: &Setup, corner: Probe3dCorner) -> OriginParams {
    let (resolved, table) = (plate.resolved(), plate.table());
    let moved = |datum: &GeometryRef| match &table {
        Ok(table) => datum_at_corner(&resolved, table, datum, corner),
        Err(_) => datum.clone(),
    };
    OriginParams { corner, datum: params.datum.as_ref().map(moved), ..params.clone() }
}

/// The corner routines; the others find a centre.
pub fn finds_corner(routine: OriginStrategy) -> bool {
    matches!(routine, OriginStrategy::OutsideCorner | OriginStrategy::InsideCorner)
}

/// Whether a routine sets work Z0 on the top it touches first: all but the pocket's centre,
/// which touches no top.
pub fn sets_work_z(routine: OriginStrategy) -> bool {
    routine != OriginStrategy::PocketCenter
}

/// Which of work X0 and Y0 a routine sets, in the axes it touches sides in: both for a corner,
/// and those a centre routine centres.
pub fn sets_work_xy(routine: OriginStrategy, axes: Probe3dAxes) -> [bool; 2] {
    let corner = finds_corner(routine);
    [corner || axes != Probe3dAxes::Y, corner || axes != Probe3dAxes::X]
}

/// The parameters a routine reads besides the probe's ball: the distance in the axes it touches
/// sides in (`sets_work_xy`), and the depth below the top it touches (`sets_work_z`).
pub fn origin_fields(routine: OriginStrategy, axes: Probe3dAxes) -> OriginFields {
    OriginFields { distance: sets_work_xy(routine, axes), depth: sets_work_z(routine) }
}

/// The directions from a corner into the stock (outside) or into the pocket (inside), in X and
/// Y: a left corner's stock or pocket lies to its right, a front corner's behind it.
pub fn corner_inward(corner: Probe3dCorner) -> Vec2 {
    let left = matches!(corner, Probe3dCorner::FrontLeft | Probe3dCorner::BackLeft);
    let front = matches!(corner, Probe3dCorner::FrontLeft | Probe3dCorner::FrontRight);
    [if left { 1.0 } else { -1.0 }, if front { 1.0 } else { -1.0 }]
}
