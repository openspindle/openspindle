//! A model's picture as a scene (the model cards'): the model alone in its finish, in its own
//! frame (a fixture of parts with each part where it is in the fixture's), with a camera from the
//! front left, above, framing it as a setup's picture is framed.

use std::sync::Arc;

use openspindle_mesh::{Aabb, decode_glb};
use openspindle_ports::{Finish, Frame3};
use openspindle_scene::{OrbitCamera, Projection, Scene, Solid};

use super::convert::frame_matrix;
use super::solids::scene_finish;

/// Where the camera looks from: around Z from the front, and above, degrees.
const YAW: f32 = -30.0;
const PITCH: f32 = 35.0;

/// The picture of the model whose parts are `parts` (each part's GLB, where it is in the model's
/// frame) in `finish`, with `own_colours` its parts' own colours where they have them, framed for
/// a picture `aspect` wide (width / height); None when none of them decodes or there is nothing
/// to draw. A part that does not decode is left out.
pub fn model_picture(
    parts: &[(Arc<[u8]>, Frame3)],
    finish: &Finish,
    own_colours: bool,
    aspect: f32,
) -> Option<(Scene, OrbitCamera)> {
    let mut solids = Vec::new();
    let mut framed: Option<Aabb> = None;
    for (glb, frame) in parts {
        let mesh = match decode_glb(glb) {
            Ok(mesh) => mesh,
            Err(error) => {
                log::warn!("A model's picture was not drawn: {error}");
                continue;
            }
        };
        let bounds = mesh.bounds;
        if !bounds.is_valid() {
            continue;
        }
        let placement = frame_matrix(frame);
        let placed = bounds.transformed(&placement);
        framed = Some(framed.map_or(placed, |held| held.union(placed)));
        solids.push(Solid {
            fallback: bounds,
            mesh: Some(Arc::new(mesh)),
            placement,
            finish: scene_finish(finish, 1.0),
            edges: true,
            own_colours,
            pick: None,
            pick_through: false,
        });
    }
    let bounds = framed?;
    let scene = Scene { solids: Arc::new(solids), ..Scene::default() };
    let mut camera = OrbitCamera {
        yaw: YAW,
        pitch: PITCH,
        projection: Projection::Orthographic,
        ..OrbitCamera::default()
    };
    camera.fit(bounds.min, bounds.max, aspect);
    Some((scene, camera))
}
