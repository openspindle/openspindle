//! The Z1's aluminium bed, a node of the machine on its table.
//!
//! Hole centres are the axes of the bed STEP's cylindrical faces (public/models/README.md), in
//! the STEP's own coordinates: millimetres, Z up, the bed centred on the origin, its top at Z 0.

use crate::geometry::rotation::Frame3;
use crate::models::composition::{Alias, MeshSource, Node, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::{BoundingBox, ModelRef};
use crate::primitives::Point3;
use openspindle_nc::numbers::format_millimetres;

use super::points::{Face, HoleXY, UP, face_points, holes};

/// The bed's id among the table's nodes.
pub const BED: &str = "bed";

/// Its table origin's id: the point Fusion's machine model calls `O`.
pub const TABLE_ORIGIN: &str = "table-origin";

/// The bed's box in the STEP's coordinates: 206 mm square, 10.2 mm thick, its top at Z 0.
pub const BED_BOUNDS: BoundingBox = BoundingBox { min: [-103.0, -103.0, -10.2], max: [103.0, 103.0, 0.0] };

/// Where Anchor 1 is from the bed's front-left corner on its top: 15 mm in along X and Y, where
/// the L-bracket's inner corner is with its outer corner on the bed's.
pub const ANCHOR_1_FROM_BED_CORNER: Point3 = [15.0, 15.0, 0.0];

/// Where Fusion's Z1 machine model has its table point O: 15 mm in along X and Y from the
/// aluminium bed's front-left corner, on its top (the user, 2026-10-22).
pub const TABLE_ORIGIN_FROM_BED_CORNER: Point3 = [15.0, 15.0, 0.0];

/// M5 threaded holes, on the bed's top face.
pub const BED_M5_HOLES: [HoleXY; 46] = [
    [-95.5, -85.0],
    [-95.5, -18.0],
    [-92.5, 17.0],
    [-92.5, 56.0],
    [-92.5, 93.0],
    [-91.0, -58.0],
    [-81.0, 18.0],
    [-81.0, 85.0],
    [-73.0, -95.5],
    [-69.0, -60.5],
    [-69.0, -23.0],
    [-69.0, 17.0],
    [-69.0, 56.0],
    [-69.0, 93.0],
    [-63.0, -13.0],
    [-58.0, -91.0],
    [-23.0, -60.5],
    [-23.0, -23.0],
    [-23.0, 20.0],
    [-23.0, 56.0],
    [-23.0, 93.0],
    [-18.0, -95.5],
    [-8.0, -85.0],
    [-8.0, -18.0],
    [-8.0, 18.0],
    [22.0, -92.5],
    [22.0, -60.5],
    [22.0, -23.0],
    [22.0, 20.0],
    [22.0, 56.0],
    [22.0, 93.0],
    [67.0, 93.0],
    [70.0, -92.5],
    [70.0, -60.5],
    [70.0, -23.0],
    [70.0, 20.0],
    [70.0, 56.0],
    [81.0, 18.0],
    [81.0, 85.0],
    [93.0, -92.5],
    [93.0, -60.5],
    [93.0, -23.0],
    [93.0, 20.0],
    [93.0, 56.0],
    [95.5, -85.0],
    [95.5, -18.0],
];

/// 4 mm dowel pin holes; the MDF bed has 5 mm holes over the same pins.
pub const DOWEL_HOLES: [HoleXY; 17] = [
    [-95.5, -7.0],
    [-83.0, -83.0],
    [-83.0, -38.0],
    [-83.0, 7.0],
    [-83.0, 57.0],
    [-38.0, -83.0],
    [-38.0, 7.0],
    [-38.0, 57.0],
    [-7.0, -95.5],
    [7.0, -83.0],
    [7.0, -38.0],
    [7.0, 7.0],
    [7.0, 57.0],
    [57.0, -83.0],
    [57.0, -38.0],
    [57.0, 7.0],
    [95.5, -7.0],
];

/// A point `from` the bed's front-left corner on its top, in its own frame.
pub fn from_bed_corner(from: Point3) -> Point3 {
    let corner = [BED_BOUNDS.min[0], BED_BOUNDS.min[1], BED_BOUNDS.max[2]];
    [0, 1, 2].map(|axis| corner[axis] + from[axis])
}

/// Where the bed's own frame is on the table, whose origin is Anchor 1: with its Anchor 1
/// (`ANCHOR_1_FROM_BED_CORNER`) there.
pub fn bed_mount() -> Frame3 {
    Frame3::at(from_bed_corner(ANCHOR_1_FROM_BED_CORNER).map(|value| -value + 0.0))
}

/// A hole named by where it is on the table, its column (X) and row (Y): "Dowel hole X5 Y50".
fn hole_name(name: &str) -> impl Fn(Point3) -> String {
    move |point| {
        let [x, y, _] = bed_mount().apply(point);
        format!("{name} X{} Y{}", format_millimetres(x), format_millimetres(y))
    }
}

/// The Z1's aluminium bed, in its STEP's own frame, mounted on the table with its Anchor 1 at
/// the table's origin (`bed_mount`). Its points are its top face's corners and centre (facing
/// up), Fusion's table point O (`TABLE_ORIGIN_FROM_BED_CORNER`), and each dowel and M5 hole, a
/// hole along +Z a fixture's pins go into, at the hole's centre on the top (`dowel-1`…, `m5-1`…).
pub fn z1_bed() -> Node {
    let top = BED_BOUNDS.max[2];
    let mut points = face_points(&BED_BOUNDS, &[Face::Top]);
    points.push(Point {
        aliases: vec![Alias { importer: "fusion".to_owned(), name: "O".to_owned(), offset: [0.0; 3] }],
        ..Point::new(TABLE_ORIGIN, "Table Origin", from_bed_corner(TABLE_ORIGIN_FROM_BED_CORNER))
    });
    let hole = (FeatureOfSize::Internal, UP);
    points.extend(holes("dowel", hole_name("Dowel Hole"), &DOWEL_HOLES, top, [0.0; 2], hole));
    points.extend(holes("m5", hole_name("M5 Hole"), &BED_M5_HOLES, top, [0.0; 2], hole));
    let mesh = MeshSource {
        source: ModelRef::Bundled { path: "models/makera-z1-bed.glb".to_owned() },
        geometry: None,
        frame: Frame3::IDENTITY,
        bounding_box: BED_BOUNDS,
        collision_boxes: Vec::new(),
    };
    Node { mesh: Some(mesh), transform: bed_mount(), points, ..Node::empty(BED, "Z1 Bed") }
}
