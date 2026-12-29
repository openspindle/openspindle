//! A probing offer's picture, once the app has its scene.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use openspindle_app::{AppState, StrategyPictures};
use openspindle_ports::{ProbingOffer, SetupOutline, StrategyPictureKey};
use openspindle_scene::ToolSolid;

use super::StateSources;
use crate::scene_build::SceneSources;
use crate::scene_build::tool_model::look;
use crate::vm::StrategyPictureVm;

/// The offer's picture, once its scene is made; None until then, without a probe, or where it
/// has none, which shows the strategy's icon.
pub(super) fn picture(
    state: &AppState,
    plate: &SetupOutline,
    offer: &ProbingOffer,
) -> Option<StrategyPictureVm> {
    let key = StrategyPictures::key(&state.workspace.outline, plate, offer)?;
    of_key(state, &key, false)
}

/// The picture of `key` once its scene is made, a flow's corner `tile` or not, its probe the key's
/// library tool as the 3D view draws it: its model once its mesh is read, else the shape its
/// record describes. Its id changes when its probe's mesh arrives, so it is drawn again.
pub(super) fn of_key(state: &AppState, key: &StrategyPictureKey, tile: bool) -> Option<StrategyPictureVm> {
    let scene = state.pictures.scene(key)?;
    let tool = state.workspace.outline.tools.iter().find(|tool| tool.id == key.tool);
    let sources = StateSources(state);
    let mesh = tool.and_then(|tool| tool.model_ref()).and_then(|model| sources.mesh(&model));
    let probe: Arc<[ToolSolid]> = tool.map(|tool| look(tool, mesh)).unwrap_or_default().into();
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    mesh.map(Arc::as_ptr).hash(&mut hasher);
    Some(StrategyPictureVm { id: hasher.finish(), scene: Arc::clone(scene), probe, tile })
}
