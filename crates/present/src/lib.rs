//! Turns application state into view models and the viewer's scene.
//!
//! The [`Presenter`] reads the app's state each frame and hands back an [`AppView`]: plain view
//! models the UI draws, each control carrying the command it emits and whether it is available
//! (machine controls only ever as the machine's snapshot decides). The scene is built by
//! [`build_scene`], memoised per layer, so an unchanged layer is the same `Arc` frame to frame.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod approval;
pub mod format;
pub mod icon;
pub mod image;
mod presenter;
mod scene_build;
pub(crate) mod tool_shape;
mod vm;

pub use icon::IconId;
pub use image::{ImageKey, ImageVm};
pub use presenter::Presenter;
/// A reason as the user's views say it, for clients that read the app's state (agents).
pub use presenter::reason_words::reason_text;
pub use scene_build::{
    ModelFinish, ModelPick, ModelSceneInput, ModelSceneMemo, PATH_DISPLAY_LIFT, PictureLooks, SEMI_OPACITY,
    SETUP_GAP, SceneInput, SceneMemo, ScenePick, ScenePicks, SceneSources, SetupLayout, ShownToolpath,
    Visibilities, WORK_AXIS_LENGTH, build_scene, frame_matrix, model_picture, model_scene, picture_look,
    setup_picture,
};
pub use vm::*;
