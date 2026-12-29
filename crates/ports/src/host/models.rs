//! The models store: the library of models (the machine, fixtures, anything uploaded, each
//! tagged with what it is for) and the meshes they are drawn with.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::assets::ModelRef;
use crate::project::BoundingBox;
use crate::project::composition::Category;

pub use openspindle_domain::models::model::ModelFormat;

/// A STEP file's extensions: the one file type a user adds models from.
pub const STEP_EXTENSIONS: [&str; 2] = ["step", "stp"];

/// The file a model was added from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSourceInfo {
    pub format: ModelFormat,
    pub file_name: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshSize {
    pub bytes: u64,
    pub triangles: u64,
}

/// A model's asset (the domain's `ModelAsset`): one model of the library, or of a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAssetInfo {
    pub id: String,
    pub name: String,
    pub source: Option<ModelSourceInfo>,
    pub mesh: MeshSize,
    /// Its box, mm, Z up, in its own frame.
    pub bounds: BoundingBox,
    pub added_at: Millis,
    /// Its appearance's colour, `#rrggbb`, when its file gives one (a Autodesk Fusion part's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    /// The boxes its bodies fill, in the same frame as `bounds`, measured from its mesh; empty
    /// for a model of one body, or one measured before bodies were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BoundingBox>,
}

/// A model of the library (the domain's `Model`) as the Models dialog and Home list it: the
/// user's own, and those that come with the app (a machine's, its fixtures').
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    /// What it is found by: its name whatever Autodesk Fusion adds to it, its case and its spacing
    /// (the domain's `model_key`).
    pub key: String,
    pub categories: Vec<Category>,
    /// It comes with the app: read from its machine's machine definition, it is never changed or removed.
    pub bundled: bool,
    /// The first mesh it draws, which its picture shows; None when it draws only boxes or nothing.
    pub drawn: Option<ModelRef>,
    /// The box its meshes fill, mm, Z up, in its own frame; None when it draws nothing.
    pub bounds: Option<BoundingBox>,
    /// The file it was uploaded from, when it is a model of one upload's mesh.
    pub source: Option<ModelSourceInfo>,
    /// The triangles of the meshes of the library it draws.
    pub triangles: u64,
    /// Its mesh's colour, `#rrggbb`, when its file gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    /// The model itself, as its document edits it.
    pub model: crate::composition::Model,
}

/// A model to add: its file's name and bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct NewModel {
    pub name: String,
    pub file_name: String,
    pub format: ModelFormat,
    pub bytes: Arc<[u8]>,
}

impl std::fmt::Debug for NewModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewModel")
            .field("name", &self.name)
            .field("file_name", &self.file_name)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}
