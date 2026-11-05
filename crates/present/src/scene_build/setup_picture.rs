//! A setup's picture as a scene (Home's project tiles): its stock, part and toolpath as the 3D
//! view draws them, with nothing else (no bed, fixtures, grid, markers or labels), and a camera
//! from the front left, above, framing the stock and part.

use std::sync::Arc;

use openspindle_mesh::{Aabb, MeshData, decode_glb};
use openspindle_ports::composition::MaterialLibrary;
use openspindle_ports::{ItemRef, ModelRef, Outline, SetupId, ToolpathData, Visibility};
use openspindle_scene::{OrbitCamera, Projection, Scene, Solid};

use super::nodes::model_of;
use super::{SceneInput, SceneMemo, SceneSources, Visibilities, build_scene};

/// Where the camera looks from: around Z from the front, and above the bed, degrees.
const YAW: f32 = -30.0;
const PITCH: f32 = 35.0;

/// The setup's toolpath and its part's mesh, the stock and part shown as Auto shows them.
struct Sources {
    plate: SetupId,
    toolpath: Option<Arc<ToolpathData>>,
    part: Option<(ModelRef, Arc<MeshData>)>,
}

impl SceneSources for Sources {
    fn toolpath(&self, plate: &SetupId) -> Option<&Arc<ToolpathData>> {
        self.toolpath.as_ref().filter(|_| *plate == self.plate)
    }

    fn mesh(&self, key: &ModelRef) -> Option<&Arc<MeshData>> {
        self.part.as_ref().filter(|(part, _)| part == key).map(|(_, mesh)| mesh)
    }

    fn hidden(&self, _item: &ItemRef) -> bool {
        false
    }

    fn hides_nothing(&self) -> bool {
        true
    }

    /// Its stock and part are never of a library material.
    fn materials(&self) -> Option<&Arc<MaterialLibrary>> {
        None
    }

    fn visibility(&self) -> Visibilities {
        Visibilities {
            fixtures: Visibility::Hide,
            bed: Visibility::Hide,
            grid: Visibility::Hide,
            ..Visibilities::AUTO
        }
    }
}

/// The picture of `setup` in `outline` with its part's model (`part`, a GLB) and its `toolpath`,
/// framed for a picture `aspect` wide (width / height); None without the setup, or with nothing
/// of it to draw.
pub fn setup_picture(
    outline: &Outline,
    plate: &SetupId,
    part: Option<&[u8]>,
    toolpath: Option<Arc<ToolpathData>>,
    aspect: f32,
) -> Option<(Scene, OrbitCamera)> {
    let mut only = outline.clone();
    only.setups.retain(|candidate| candidate.id == *plate);
    let shown = only.setups.first()?;
    let part =
        shown.assembly.part.as_ref().and_then(|id| model_of(shown, id)).zip(part).and_then(|(model, glb)| {
            match decode_glb(glb) {
                Ok(mesh) => Some((model.clone(), Arc::new(mesh))),
                Err(error) => {
                    log::warn!("A project's part was left out of its picture: {error}");
                    None
                }
            }
        });
    let sources = Sources { plate: plate.clone(), toolpath, part };
    let only = Arc::new(only);
    let input = SceneInput {
        toolpath: super::ShownToolpath::Setup(plate.clone()),
        outline: &only,
        sources: &sources,
        active: Some(plate),
        selected: None,
        selection: &[],
        picking: None,
        standing_tools: false,
        flow_tool: None,
        coordinates: Vec::new(),
        trim_travel: true,
    };
    let built = build_scene(&input, &mut SceneMemo::default());
    let scene =
        Scene { solids: built.solids.clone(), toolpaths: built.toolpaths.clone(), ..Scene::default() };
    let bounds = framed(&scene)?;
    let mut camera = OrbitCamera {
        yaw: YAW,
        pitch: PITCH,
        projection: Projection::Orthographic,
        ..OrbitCamera::default()
    };
    camera.fit(bounds.min, bounds.max, aspect);
    Some((scene, camera))
}

/// What the camera frames: the stock and part, and the toolpath's reach across them, not above
/// them (its retracts and links rise out of the picture); the toolpath alone without either.
fn framed(scene: &Scene) -> Option<Aabb> {
    let paths = scene
        .toolpaths
        .iter()
        .filter_map(|path| path.bounds(false))
        .filter(Aabb::is_valid)
        .reduce(Aabb::union);
    let Some(solids) = scene.solids.iter().map(Solid::bounds).filter(Aabb::is_valid).reduce(Aabb::union)
    else {
        return paths;
    };
    let Some(paths) = paths else { return Some(solids) };
    let mut across = paths;
    across.min.z = solids.min.z;
    across.max.z = solids.max.z;
    Some(solids.union(across))
}
