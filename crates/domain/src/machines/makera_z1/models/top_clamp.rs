//! Makera's top clamp.

use crate::geometry::rotation::Frame3;
use crate::models::composition::{MeshSource, Model, Node, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::{BoundingBox, ModelRef};

use super::super::points::{DOWN, HoleXY, holes};
use super::{aluminium, fixture};

/// Its id among the machine definition's accessories.
pub const Z1_TOP_CLAMP: &str = "z1-top-clamp";

/// Where the STEP's origin, which the slot is measured from, is in the clamp's frame.
pub const CLAMP_STEP_ORIGIN: HoleXY = [-32.5, -10.0];

/// The centres of the slot's round ends, in the STEP's coordinates turned Z up.
pub const SLOT_ENDS: [HoleXY; 2] = [[9.5, 10.0], [55.5, 10.0]];

/// Its box: 65 × 20 × 5 mm, centred on its frame's origin, on its underside.
pub const CLAMP_BOUNDS: BoundingBox = BoundingBox { min: [-32.5, -10.0, 0.0], max: [32.5, 10.0, 5.0] };

const fn solid(min: [f64; 3], max: [f64; 3]) -> BoundingBox {
    BoundingBox { min, max }
}

/// The plate as solid boxes in its frame, from its model: the pad 2 mm in from each edge, with
/// the 6.5 mm slot through it from X −26.25 to 26.25, and the steps around it, from 1 mm up at
/// the +X end and front and from 3.5 mm up at the −X end and back.
pub const CLAMP_SOLIDS: [BoundingBox; 8] = [
    solid([-30.5, -8.0, 0.0], [30.5, -3.25, 5.0]),
    solid([-30.5, 3.25, 0.0], [30.5, 8.0, 5.0]),
    solid([-30.5, -3.25, 0.0], [-26.25, 3.25, 5.0]),
    solid([26.25, -3.25, 0.0], [30.5, 3.25, 5.0]),
    solid([-32.5, -10.0, 1.0], [32.5, -8.0, 5.0]),
    solid([30.5, -8.0, 1.0], [32.5, 8.0, 5.0]),
    solid([-32.5, 8.0, 3.5], [32.5, 10.0, 5.0]),
    solid([-32.5, -8.0, 3.5], [-30.5, 8.0, 5.0]),
];

/// The middle of each step's inner edge, where the stock's top edge goes: its id, its name and
/// where it is.
pub const CLAMP_STEPS: [(&str, &str, [f64; 3]); 4] = [
    ("step-1mm-end", "1 mm step, end", [30.5, 0.0, 1.0]),
    ("step-1mm-side", "1 mm step, side", [0.0, -8.0, 1.0]),
    ("step-3.5mm-end", "3.5 mm step, end", [-30.5, 0.0, 3.5]),
    ("step-3.5mm-side", "3.5 mm step, side", [0.0, 8.0, 3.5]),
];

/// Makera's top clamp, a 65 × 20 × 5 mm plate screwed to the bed with an M5 screw through its
/// 46 mm slot. Its underside is a pad with a 2 mm wide step around it, 1 mm high at its +X end
/// and front and 3.5 mm high at its −X end and back: the pad stands beside the stock and a step
/// holds the stock's edge. Its frame centres its footprint, which is the slot's centre, on its
/// underside (its STEP turned Z up and moved by −32.5, −10 mm). Its points are the slot's centre
/// and round ends on the underside, opening down, and the steps' edges (`CLAMP_STEPS`).
pub fn z1_top_clamp() -> Model {
    let slot = (FeatureOfSize::Internal, DOWN);
    let mut points = vec![
        Point::new("slot-center", "Slot Center", [0.0; 3])
            .with_feature(FeatureOfSize::Internal)
            .with_axis(DOWN),
    ];
    points.extend(holes("slot-end", |_| "Slot End".to_owned(), &SLOT_ENDS, 0.0, CLAMP_STEP_ORIGIN, slot));
    points.extend(CLAMP_STEPS.iter().map(|(id, name, at)| Point::new(id, name, *at)));
    let mesh = MeshSource {
        source: ModelRef::Bundled { path: "models/makera-z1-top-clamp.glb".to_owned() },
        geometry: None,
        frame: Frame3::at([CLAMP_STEP_ORIGIN[0], CLAMP_STEP_ORIGIN[1], 0.0]),
        bounding_box: CLAMP_BOUNDS,
        collision_boxes: CLAMP_SOLIDS.to_vec(),
    };
    let root = Node { mesh: Some(mesh), points, ..Node::empty(Z1_TOP_CLAMP, "Top Clamp") };
    fixture(root, aluminium())
}
