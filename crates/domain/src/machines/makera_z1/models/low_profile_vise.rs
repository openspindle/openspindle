//! Makera's Low Profile Vise for the Z1: the user's Fusion design of it, Z up with its origin at
//! its front-left bottom, as Send Fixture to OpenSpindle sent it (`low_profile_vise_design`, made
//! by `cargo xtask kit-model`): its plate, its fixed jaw and its sliding jaw, each jaw with its
//! jaw grip, and their named points. Nothing of it is typed here but what its points are (its
//! locating pins, its underside, its floor and its jaws' faces) and the sliding jaw's slide.

use crate::geometry::rotation::round_nm;
use crate::geometry::vec3::{dot, minus};
use crate::models::composition::{JointMotion, Model, Node, NodeId, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::BoundingBox;
use crate::primitives::Point3;

use super::super::points::{DOWN, UP};
use super::low_profile_vise_design::design;
use super::{aluminium, fixture};

/// Its id among the machine definition's accessories.
pub const Z1_LOW_PROFILE_VISE: &str = "z1-low-profile-vise";

/// Its parts' ids, each jaw's face a point of it by the same id.
pub const PLATE: &str = "plate";
pub const FIXED_JAW: &str = "fixed-jaw";
pub const SLIDING_JAW: &str = "sliding-jaw";

/// Its locating pins, points of the plate (the design's `os:mount-1` and `os:mount-2`), pressed
/// into its underside and standing down out of it.
pub const VISE_PINS: [&str; 2] = ["mount-1", "mount-2"];

/// The plate's underside's centre, facing down: what the vise rests on the bed by.
pub const UNDERSIDE: &str = "underside";

/// The plate's floor between the jaws, facing up, which the stock rests on.
pub const FLOOR: &str = "floor";

/// The way the sliding jaw opens, in the vise's frame.
const OPENS: Point3 = [1.0, 0.0, 0.0];

/// How far the sliding jaw opens from closed on the fixed jaw's face, mm.
const JAW_TRAVEL: f64 = 152.0;

/// Its point `id` of the part `part`, given `axis` (in the vise's frame) and, where it has one,
/// `feature`.
fn mark(root: &mut Node, part: &str, id: &str, axis: Point3, feature: Option<FeatureOfSize>) {
    let Some(child) = root.children.iter_mut().find(|child| child.id.as_str() == part) else { return };
    let direction = child.transform.unturn(axis).map(|value| value + 0.0);
    if let Some(point) = child.points.iter_mut().find(|point| point.id == id) {
        point.direction = Some(direction);
        point.feature = feature.or(point.feature);
    }
}

/// Where the face of the jaw `part` (its point of its own id) is, in the vise's frame.
fn face(root: &Node, part: &str) -> Option<Point3> {
    let node = root.child(&NodeId::new(part))?;
    node.point(part).map(|point| node.transform.apply(point.position))
}

/// The sliding jaw on its slide: along `OPENS`, from 0, closed on the fixed jaw's face, to
/// `JAW_TRAVEL`; mounted at its slide's 0, as far back from where the design has it as its face
/// is from the fixed jaw's along the slide.
fn slide(root: &mut Node) {
    let (Some(fixed), Some(sliding)) = (face(root, FIXED_JAW), face(root, SLIDING_JAW)) else { return };
    let open = dot(minus(sliding, fixed), OPENS);
    let Some(jaw) = root.children.iter_mut().find(|child| child.id.as_str() == SLIDING_JAW) else { return };
    let axis = jaw.transform.unturn(OPENS).map(|value| value + 0.0);
    let joint = JointMotion::Slider { axis, min: 0.0, max: JAW_TRAVEL };
    let mount = jaw.transform.compose(&joint.frame(-open)).snapped();
    jaw.transform = mount.with_origin(mount.origin.map(round_nm));
    jaw.joint = joint;
}

/// Makera's Low Profile Vise: its plate with the fixed jaw, its pins (`VISE_PINS`) along −Z out of
/// the plate's underside (`UNDERSIDE`), and a jaw that slides along +X to open, closed on the fixed
/// jaw's face at 0. The fixed jaw's face faces +X, the sliding jaw's −X, the floor up.
pub fn z1_low_profile_vise() -> Model {
    let mut root = Node {
        id: NodeId::new(Z1_LOW_PROFILE_VISE),
        name: "Makera Z1 Low Profile Vise".to_owned(),
        ..design()
    };
    for pin in VISE_PINS {
        mark(&mut root, PLATE, pin, DOWN, Some(FeatureOfSize::External));
    }
    mark(&mut root, PLATE, FLOOR, UP, None);
    mark(&mut root, FIXED_JAW, FIXED_JAW, OPENS, None);
    mark(&mut root, SLIDING_JAW, SLIDING_JAW, OPENS.map(|value| -value + 0.0), None);
    slide(&mut root);
    if let Some(plate) = root.children.iter_mut().find(|child| child.id.as_str() == PLATE)
        && let Some(BoundingBox { min, max }) = plate.mesh.as_ref().map(|mesh| mesh.bounding_box)
    {
        let middle = |axis: usize| (min[axis] + max[axis]) / 2.0;
        plate.points.push(Point::new(UNDERSIDE, "Underside", [middle(0), middle(1), min[2]]).with_axis(DOWN));
    }
    fixture(root, aluminium())
}
