//! What the model cards share: a model's picture as the app has it (`HomePictures::models`, kept
//! by `model_picture_id`).

use openspindle_app::{AppState, model_picture_id};
use openspindle_ports::ModelRef;

use super::home::picture;
use crate::icon::IconId;
use crate::vm::ModelPictureVm;

/// `model`'s picture: waiting until it is first found or drawn, `icon` without a model or when it
/// could not be drawn.
pub(super) fn model_picture(state: &AppState, model: Option<&ModelRef>, icon: IconId) -> ModelPictureVm {
    let Some(id) = model.and_then(model_picture_id) else { return ModelPictureVm::Icon(icon) };
    kept_picture(state, &id, icon)
}

/// The picture kept by `id` (`HomePictures::models`).
pub(super) fn kept_picture(state: &AppState, id: &str, icon: IconId) -> ModelPictureVm {
    // Waiting while it is not looked up yet: the app finds or draws it next.
    picture(state.home.models.get(id), &format!("model/{id}"), icon)
}
