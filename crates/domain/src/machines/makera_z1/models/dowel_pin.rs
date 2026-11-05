//! The Z1's dowel pin.

use crate::geometry::rotation::Frame3;
use crate::models::composition::{MeshSource, Model, Node, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::{BoundingBox, ModelRef};

use super::super::points::DOWN;
use super::{fixture, steel};

/// Its id among the machine definition's accessories.
pub const Z1_DOWEL_PIN: &str = "z1-dowel-pin";

/// Its box: 4 mm thick, 7 mm below the surface it stands in and 4 mm proud of it.
pub const PIN_BOUNDS: BoundingBox = BoundingBox { min: [-2.0, -2.0, -7.0], max: [2.0, 2.0, 4.0] };

/// A 4 × 11 mm dowel pin in one of the bed's dowel holes, into a bracket's or another fixture's
/// pin holes. Its frame starts where it stands in that surface; its one point is its centre
/// there, a pin along −Z, into the hole.
pub fn z1_dowel_pin() -> Model {
    let mesh = MeshSource {
        source: ModelRef::Bundled { path: "models/makera-z1-dowel-pin.glb".to_owned() },
        geometry: None,
        frame: Frame3::at([0.0, 0.0, PIN_BOUNDS.min[2]]),
        bounding_box: PIN_BOUNDS,
        collision_boxes: Vec::new(),
    };
    let root = Node {
        mesh: Some(mesh),
        points: vec![
            Point::new("center", "Center", [0.0; 3]).with_feature(FeatureOfSize::External).with_axis(DOWN),
        ],
        ..Node::empty(Z1_DOWEL_PIN, "Dowel Pin")
    };
    fixture(root, steel())
}
