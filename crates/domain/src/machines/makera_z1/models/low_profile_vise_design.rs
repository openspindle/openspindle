//! Made by `cargo xtask kit-model` from the Models library's "Makera Z1 Low Profile Vise", as Send fixture to
//! OpenSpindle sent it from Autodesk Fusion: do not edit. Send the design again and run the task.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use crate::geometry::rotation::Frame3;
use crate::models::composition::{Alias, JointMotion, MeshSource, Node, Point};
use crate::models::geometry::Geometry;
use crate::models::model::{BoundingBox, ModelRef};

/// The parts' exact geometry, by their meshes' files, as Fusion's STEP of the design held it.
static GEOMETRY: LazyLock<HashMap<String, Arc<Geometry>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("low_profile_vise_design.json")).unwrap_or_default());

/// The exact geometry of the part `file` draws.
fn geometry(file: &str) -> Option<Arc<Geometry>> {
    GEOMETRY.get(file).cloned()
}

/// The design's node tree, in the frame it was authored in.
pub(crate) fn design() -> Node {
    Node {
        children: vec![
            Node {
                mesh: Some(MeshSource {
                    source: ModelRef::Bundled {
                        path: "models/makera-z1-low-profile-vise-plate.glb".to_owned(),
                    },
                    frame: Frame3::IDENTITY,
                    bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [226.0, 103.0, 15.15] },
                    collision_boxes: vec![],
                    geometry: geometry("makera-z1-low-profile-vise-plate.glb"),
                }),
                points: vec![
                    Point {
                        aliases: vec![Alias {
                            importer: "fusion".to_owned(),
                            name: "os:mount-1".to_owned(),
                            offset: [0.0, 0.0, 0.0],
                        }],
                        ..Point::new("mount-1", "mount-1", [17.5, 96.0, 0.0])
                    },
                    Point {
                        aliases: vec![Alias {
                            importer: "fusion".to_owned(),
                            name: "os:mount-2".to_owned(),
                            offset: [0.0, 0.0, 0.0],
                        }],
                        ..Point::new("mount-2", "mount-2", [208.5, 96.0, 0.0])
                    },
                    Point {
                        aliases: vec![Alias {
                            importer: "fusion".to_owned(),
                            name: "os:floor".to_owned(),
                            offset: [0.0, 0.0, 0.0],
                        }],
                        ..Point::new("floor", "floor", [113.0, 51.5, 15.15])
                    },
                    Point {
                        aliases: vec![Alias {
                            importer: "fusion".to_owned(),
                            name: "os:attachment".to_owned(),
                            offset: [0.0, 0.0, 0.0],
                        }],
                        ..Point::new("attachment", "attachment", [25.0, 15.0, 0.0])
                    },
                ],
                ..Node::empty("plate", "Plate")
            },
            Node {
                mesh: Some(MeshSource {
                    source: ModelRef::Bundled {
                        path: "models/makera-z1-low-profile-vise-fixed-jaw.glb".to_owned(),
                    },
                    frame: Frame3::IDENTITY,
                    bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [25.0, 100.0, 14.3] },
                    collision_boxes: vec![],
                    geometry: geometry("makera-z1-low-profile-vise-fixed-jaw.glb"),
                }),
                transform: Frame3::at([-0.2, 1.495128, 12.6]),
                points: vec![Point {
                    aliases: vec![Alias {
                        importer: "fusion".to_owned(),
                        name: "os:fixed-jaw".to_owned(),
                        offset: [0.0, 0.0, 0.0],
                    }],
                    ..Point::new("fixed-jaw", "fixed-jaw", [37.0, -0.0226, 2.55])
                }],
                children: vec![Node {
                    mesh: Some(MeshSource {
                        source: ModelRef::Bundled {
                            path: "models/makera-z1-low-profile-vise-fixed-jaw-jaw-grip.glb".to_owned(),
                        },
                        frame: Frame3::IDENTITY,
                        bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [12.0, 100.0, 20.0] },
                        collision_boxes: vec![],
                        geometry: geometry("makera-z1-low-profile-vise-fixed-jaw-jaw-grip.glb"),
                    }),
                    transform: Frame3::at([25.0, -0.022564, 2.55]),
                    ..Node::empty("jaw-grip", "Jaw Grip")
                }],
                ..Node::empty("fixed-jaw", "Fixed Jaw")
            },
            Node {
                mesh: Some(MeshSource {
                    source: ModelRef::Bundled {
                        path: "models/makera-z1-low-profile-vise-sliding-jaw.glb".to_owned(),
                    },
                    frame: Frame3::IDENTITY,
                    bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [25.0, 100.0, 14.3] },
                    collision_boxes: vec![],
                    geometry: geometry("makera-z1-low-profile-vise-sliding-jaw.glb"),
                }),
                transform: Frame3 {
                    origin: [125.5, 101.45, 12.6],
                    x: [-1.0, 0.0, 0.0],
                    y: [0.0, -1.0, 0.0],
                    z: [0.0, 0.0, 1.0],
                },
                joint: JointMotion::Slider { axis: [-1.0, 0.0, 0.0], min: -51.7, max: 100.5 },
                points: vec![Point {
                    aliases: vec![Alias {
                        importer: "fusion".to_owned(),
                        name: "os:sliding-jaw".to_owned(),
                        offset: [0.0, 0.0, 0.0],
                    }],
                    ..Point::new("sliding-jaw", "sliding-jaw", [37.0, 99.9774, 2.55])
                }],
                children: vec![Node {
                    mesh: Some(MeshSource {
                        source: ModelRef::Bundled {
                            path: "models/makera-z1-low-profile-vise-sliding-jaw-jaw-grip.glb".to_owned(),
                        },
                        frame: Frame3::IDENTITY,
                        bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [12.0, 100.0, 20.0] },
                        collision_boxes: vec![],
                        geometry: geometry("makera-z1-low-profile-vise-sliding-jaw-jaw-grip.glb"),
                    }),
                    transform: Frame3::at([25.0, -0.022564, 2.55]),
                    ..Node::empty("jaw-grip", "Jaw Grip")
                }],
                ..Node::empty("sliding-jaw", "Sliding Jaw")
            },
        ],
        ..Node::empty("makera-z1-low-profile-vise", "Makera Z1 Low Profile Vise")
    }
}
