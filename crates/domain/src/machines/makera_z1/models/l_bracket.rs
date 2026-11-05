//! The Z1's L-brackets, which stock is pushed into the inner corner of.

use crate::geometry::rotation::Frame3;
use crate::models::composition::{MeshSource, Model, Node, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::{BoundingBox, ModelRef};

use super::super::points::{DOWN, HoleXY, holes};
use super::{aluminium, fixture};

/// Where the STEP's origin, which the holes are measured from, is in the brackets' frame.
pub const BRACKET_STEP_ORIGIN: HoleXY = [103.0, 103.0];

/// Its dowel holes, over two of the bed's dowel pins, in the STEP's coordinates.
pub const BRACKET_DOWEL_HOLES: [HoleXY; 2] = [[-95.5, -7.0], [-7.0, -95.5]];

/// Its screw holes, over three of the MDF bed's M5 holes, in the STEP's coordinates.
pub const BRACKET_SCREW_HOLES: [HoleXY; 3] = [[-95.5, -18.0], [-73.0, -95.5], [-18.0, -95.5]];

/// How long each arm is.
pub const ARM_LENGTH: f64 = 100.0;
/// How wide each arm is.
pub const ARM_WIDTH: f64 = 15.0;

/// The thick and thin brackets' ids among the machine definition's accessories, and how tall their arms are.
pub const Z1_BRACKET_THICK: &str = "z1-bracket-thick";
pub const Z1_BRACKET_THIN: &str = "z1-bracket-thin";
pub const THICK_HEIGHT: f64 = 15.0;
pub const THIN_HEIGHT: f64 = 5.0;

/// An L-bracket with its id, name, bundled model and how tall its arms are. Its frame starts at
/// its outer corner (its STEP moved by +103 mm); its points are on its underside, which rests on
/// the bed: its corners, and its dowel and screw holes, opening down. The 15 mm arms put the
/// inner corner, where the stock goes, at X 15, Y 15.
fn z1_l_bracket(id: &str, name: &str, path: &str, height: f64) -> Model {
    let hole = (FeatureOfSize::Internal, DOWN);
    let mut points = vec![
        Point::new("inner-corner", "Inner Corner", [ARM_WIDTH, ARM_WIDTH, 0.0]),
        Point::new("outer-corner", "Outer Corner", [0.0; 3]),
    ];
    let named = |name: &'static str| move |_| name.to_owned();
    points.extend(holes("dowel", named("Dowel Hole"), &BRACKET_DOWEL_HOLES, 0.0, BRACKET_STEP_ORIGIN, hole));
    points.extend(holes("screw", named("Screw Hole"), &BRACKET_SCREW_HOLES, 0.0, BRACKET_STEP_ORIGIN, hole));
    let mesh = MeshSource {
        source: ModelRef::Bundled { path: path.to_owned() },
        geometry: None,
        frame: Frame3::at([BRACKET_STEP_ORIGIN[0], BRACKET_STEP_ORIGIN[1], 0.0]),
        bounding_box: BoundingBox { min: [0.0; 3], max: [ARM_LENGTH, ARM_LENGTH, height] },
        // Its two arms, along X at the front and along Y at the left, without its screw holes.
        collision_boxes: vec![
            BoundingBox { min: [0.0; 3], max: [ARM_LENGTH, ARM_WIDTH, height] },
            BoundingBox { min: [0.0, ARM_WIDTH, 0.0], max: [ARM_WIDTH, ARM_LENGTH, height] },
        ],
    };
    let root = Node { mesh: Some(mesh), points, ..Node::empty(id, name) };
    fixture(root, aluminium())
}

/// The 15 mm tall L-bracket.
pub fn z1_l_bracket_thick() -> Model {
    z1_l_bracket(Z1_BRACKET_THICK, "L-Bracket Thick", "models/makera-z1-bracket-thick.glb", THICK_HEIGHT)
}

/// The 5 mm tall L-bracket.
pub fn z1_l_bracket_thin() -> Model {
    z1_l_bracket(Z1_BRACKET_THIN, "L-Bracket Thin", "models/makera-z1-bracket-thin.glb", THIN_HEIGHT)
}
