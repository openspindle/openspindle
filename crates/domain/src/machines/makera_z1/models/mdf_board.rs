//! The Z1's MDF bed: a 6 mm board laid on the aluminium bed with its dowel holes over the bed's.

use crate::geometry::rotation::Frame3;
use crate::models::composition::{MeshSource, Model, Node, Point};
use crate::models::geometry::FeatureOfSize;
use crate::models::model::{BoundingBox, ModelRef};

use super::super::bed::DOWEL_HOLES;
use super::super::points::{DOWN, Face, HoleXY, UP, face_points, holes};
use super::{fixture, mdf};

/// Its id among the machine definition's accessories.
pub const Z1_MDF_BOARD: &str = "z1-mdf-board";

/// Its underside's centre, facing down: what it rests on the bed by.
pub const UNDERSIDE: &str = "underside";

/// Its box in its STEP's coordinates: as large as the aluminium bed, 6 mm thick, its underside
/// at Z 0.
pub const MDF_BOUNDS: BoundingBox = BoundingBox { min: [-103.0, -103.0, 0.0], max: [103.0, 103.0, 6.0] };

/// Counterbored M5 through holes: the aluminium bed's holes the MDF bed leaves open.
pub const MDF_M5_HOLES: [HoleXY; 36] = [
    [-95.5, -18.0],
    [-92.5, 17.0],
    [-92.5, 56.0],
    [-92.5, 93.0],
    [-91.0, -58.0],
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
    [93.0, -92.5],
    [93.0, -60.5],
    [93.0, -23.0],
    [93.0, 20.0],
    [93.0, 56.0],
];

/// The Z1's 6 mm MDF bed, in its STEP's own frame: centred on its Origin, its underside at Z 0.
/// Its points are its top face's corners and centre, its underside's centre (`UNDERSIDE`), and
/// its M5 and dowel holes on its top, over the aluminium bed's (`DOWEL_HOLES`).
pub fn z1_mdf_board() -> Model {
    let top = MDF_BOUNDS.max[2];
    let named = |name: &'static str| move |_| name.to_owned();
    let hole = (FeatureOfSize::Internal, UP);
    let mut points = face_points(&MDF_BOUNDS, &[Face::Top]);
    points.extend(holes("m5", named("M5 Hole"), &MDF_M5_HOLES, top, [0.0; 2], hole));
    points.extend(holes("dowel", named("Dowel Hole"), &DOWEL_HOLES, top, [0.0; 2], hole));
    points.push(Point::new(UNDERSIDE, "Underside", [0.0; 3]).with_axis(DOWN));
    let mesh = MeshSource {
        source: ModelRef::Bundled { path: "models/makera-z1-mdf-bed.glb".to_owned() },
        geometry: None,
        frame: Frame3::IDENTITY,
        bounding_box: MDF_BOUNDS,
        collision_boxes: Vec::new(),
    };
    let root = Node { mesh: Some(mesh), points, ..Node::empty(Z1_MDF_BOARD, "MDF Bed") };
    fixture(root, mdf("mdf-black", "MDF, black", "#303332"))
}
