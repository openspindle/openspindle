//! How the Z1's machine definition authors its models' points: the corners and centres of a box's faces, and
//! patterns of holes measured on a face.

use crate::models::composition::Point;
use crate::models::geometry::FeatureOfSize;
use crate::models::model::BoundingBox;
use crate::primitives::Point3;

/// A hole's X and Y on the face it opens in, mm.
pub type HoleXY = [f64; 2];

/// Up: a top face's normal, a hole's axis on a top face.
pub const UP: Point3 = [0.0, 0.0, 1.0];

/// Down: an underside's normal, a pin's axis below it, a hole's axis in an underside.
pub const DOWN: Point3 = [0.0, 0.0, -1.0];

/// A face of a box that `face_points` gives the corners and centre of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Top,
}

impl Face {
    const fn word(self) -> &'static str {
        match self {
            Self::Top => "top",
        }
    }

    fn z(self, bounds: &BoundingBox) -> f64 {
        match self {
            Self::Top => bounds.max[2],
        }
    }
}

/// A box's corners on a face by their sides in X and Y: front the minimum Y side, left the
/// minimum X side.
const CORNERS: [(&str, &str, bool, bool); 4] = [
    ("front-left", "Front-left", false, false),
    ("front-right", "Front-right", true, false),
    ("back-left", "Back-left", false, true),
    ("back-right", "Back-right", true, true),
];

/// The corners of each of a box's `faces`, then each one's centre, facing out of the box
/// ("front-left-top", "top-center").
pub fn face_points(bounds: &BoundingBox, faces: &[Face]) -> Vec<Point> {
    let side = |axis: usize, max: bool| if max { bounds.max[axis] } else { bounds.min[axis] };
    let corners = faces.iter().flat_map(|&face| {
        CORNERS.iter().map(move |&(id, name, x, y)| {
            Point::new(
                &format!("{id}-{}", face.word()),
                &format!("{name} {}", face.word()),
                [side(0, x), side(1, y), face.z(bounds)],
            )
        })
    });
    let centres = faces.iter().map(|&face| {
        let (name, normal) = match face {
            Face::Top => ("Top Center", UP),
        };
        let middle = |axis: usize| (bounds.min[axis] + bounds.max[axis]) / 2.0;
        Point::new(&format!("{}-center", face.word()), name, [middle(0), middle(1), face.z(bounds)])
            .with_axis(normal)
    });
    corners.chain(centres).collect()
}

/// A pattern of holes (or a slot's round ends: internal, `feature`) on a face at `height`,
/// along `axis`, numbered from 1 (`dowel-1`, `dowel-2`…), each named by `name` for where it is; `shift` moves
/// them from the frame they were measured in.
pub fn holes(
    prefix: &str,
    name: impl Fn(Point3) -> String,
    holes: &[HoleXY],
    height: f64,
    shift: HoleXY,
    (feature, axis): (FeatureOfSize, Point3),
) -> Vec<Point> {
    holes
        .iter()
        .enumerate()
        .map(|(index, [x, y])| {
            let at = [x + shift[0], y + shift[1], height];
            Point::new(&format!("{prefix}-{}", index + 1), &name(at), at)
                .with_feature(feature)
                .with_axis(axis)
        })
        .collect()
}
