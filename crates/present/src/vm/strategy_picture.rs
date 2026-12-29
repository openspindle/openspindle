//! A probing strategy's picture: its scene, which the UI renders once per theme.

use std::sync::Arc;

use openspindle_ports::StrategyScene;
use openspindle_scene::{OrbitCamera, Palette, Scene, ToolSolid};

pub use crate::scene_build::strategy::{PICTURE, PICTURE_SCALE};

/// A strategy's picture once its scene is made.
#[derive(Clone, Debug)]
pub struct StrategyPictureVm {
    /// Stable for its key: the picture's identity, which the UI renders once per theme.
    pub id: u64,
    pub(crate) scene: Arc<StrategyScene>,
    /// Its probe as the 3D view draws the library tool (`tool_model::look`), its tip at the
    /// origin.
    pub(crate) probe: Arc<[ToolSolid]>,
    /// A flow's tile (a corner): seen from the front, with each touch's search alone.
    pub(crate) tile: bool,
}

impl StrategyPictureVm {
    /// The picture's scene in `palette`'s colours and the camera it is seen from. Builds its
    /// meshes: call it once for each picture and theme drawn, not every frame.
    pub fn render(&self, palette: &Palette) -> (Scene, OrbitCamera) {
        crate::scene_build::strategy::picture_scene(&self.scene, &self.probe, palette, self.tile)
    }
}

impl PartialEq for StrategyPictureVm {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && Arc::ptr_eq(&self.scene, &other.scene)
            && Arc::ptr_eq(&self.probe, &other.probe)
            && self.tile == other.tile
    }
}
