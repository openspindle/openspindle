//! The points a probing start can be picked on: outside and inside corners, holes and centres a
//! 3D click snaps to, asked of the bodies of the setup's nodes (`ResolvedNode::body`).

use serde::{Deserialize, Serialize};

use super::setup_items::{AssemblySubject, drawn_uses};
use crate::models::composition::NodeId;
use crate::models::geometry::FeatureOfSize;
use crate::primitives::Point3;
use crate::probing::strategy::StrategyId;
use crate::probing::tasks::origin::params::Probe3dCorner;

mod bodies;
mod centers;
mod corners;
pub(in crate::setup) use bodies::*;
use centers::*;
use corners::*;

/// What a pick snaps to: an outside corner of an item's top, an inside corner where two walls
/// meet, a hole or slot to centre in, or a centre (of a top, or of a pin) to centre on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapPointKind {
    OutsideCorner,
    InsideCorner,
    Hole,
    Center,
}

impl SnapPointKind {
    /// The kind as targets name it: "outside-corner".
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OutsideCorner => "outside-corner",
            Self::InsideCorner => "inside-corner",
            Self::Hole => "hole",
            Self::Center => "center",
        }
    }
}

/// A point a probing start can be picked on, in bed millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapPoint {
    /// Unique on the setup.
    pub key: String,
    pub label: String,
    pub kind: SnapPointKind,
    /// X and Y from the bed's origin (Anchor 1 on the Z1), Z on the top of what it is on.
    pub position: Point3,
    /// Which corner a corner is, as its strategy's `corner` parameter names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<Probe3dCorner>,
    /// The occurrence it is on (an inside corner's higher wall's), as setup points name theirs: a view
    /// leaves out a hidden occurrence's targets by it.
    pub owner: NodeId,
}

/// A top a probe touches off on is at least this wide and deep, mm.
const MIN_TOP: f64 = 5.0;

/// The snap targets a strategy offers on a setup's assembly, in table coordinates, asked of the bodies
/// of the enabled nodes of the bed, the stock and the fixtures (`ResolvedNode::body`); corners
/// only on the stock and on the fixtures the tool may not cut (a board it may cut carries the
/// stock and is no wall), and none that something else stands over higher:
///
/// - an outside corner: the outside corners of their tops, each the corner it is;
/// - an inside corner: the upper ends of the upright edges where two walls meet around a lower
///   pocket, such as an L-bracket's inner corner, each the corner of its pocket it is;
/// - a pocket's centre: the bed's and the fixtures' holes and slots (internal cylinders);
/// - a boss's centre: the stock's top centre, and the pins (external cylinders);
/// - a touch-off or a height map: the outside corners, the stock's top centre, and the centres
///   of the fixtures' tops;
/// - a rectangle: the stock's top centre and the pins (a boss), and the holes (a pocket).
///
/// An outline and a straightness inspection pick edges, not points: none.
pub fn snap_points<'a>(setup: impl Into<AssemblySubject<'a>>, strategy: StrategyId) -> Vec<SnapPoint> {
    let setup = setup.into();
    let uses = drawn_uses(&setup);
    let bodies = use_bodies(&setup, &uses);
    let machine = &setup.assembly.machine.id;
    let Some(table) = setup.table() else { return Vec::new() };
    let stands: Vec<Stand> = stands(&setup.resolved, &table)
        .into_iter()
        .filter(|stand| stand.node.occurrence != *machine)
        .collect();
    let on = setup.assembly;
    match strategy {
        StrategyId::OutsideCorner => corner_targets(&outside_corners(on, &bodies, &stands)),
        StrategyId::InsideCorner => corner_targets(&inside_corners(on, &bodies, &stands)),
        StrategyId::PocketCenter => cylinder_targets(&setup, &bodies, &stands, FeatureOfSize::Internal),
        StrategyId::BossCenter => {
            let mut targets = stock_center(&setup, &bodies, &stands);
            targets.extend(cylinder_targets(&setup, &bodies, &stands, FeatureOfSize::External));
            targets
        }
        StrategyId::SingleSurface | StrategyId::HeightMap => {
            let mut targets = corner_targets(&outside_corners(on, &bodies, &stands));
            targets.extend(stock_center(&setup, &bodies, &stands));
            targets.extend(fixture_top_centers(on, &bodies, &stands));
            targets
        }
        StrategyId::RectangularFeature => {
            let mut targets = stock_center(&setup, &bodies, &stands);
            targets.extend(cylinder_targets(&setup, &bodies, &stands, FeatureOfSize::External));
            targets.extend(cylinder_targets(&setup, &bodies, &stands, FeatureOfSize::Internal));
            targets
        }
        StrategyId::OutlineTrace | StrategyId::Straightness => Vec::new(),
    }
}
