//! The kept pictures: Home's tiles' (each recent project's and each Autodesk Fusion design's) and the
//! model cards' (each model's), found in the data folder, else made (a project's or a model's
//! drawn, a design's thumbnail asked of Fusion) and kept there.

use std::collections::HashMap;
use std::path::PathBuf;

use openspindle_ports::host::{ModelInfo, Picture};
use openspindle_ports::{Finish, Frame3, ModelRef};

/// The pixels a design open in Fusion is drawn at for its tile: the widest a tile is (a quarter of
/// Home's column, about 250 points) at two pixels to the point, at 16:9 as the tiles' pictures are.
pub const DESIGN_PICTURE: [u32; 2] = [512, 288];

#[derive(Debug, Default)]
pub struct HomePictures {
    /// By project file: looked up again each time Home shows, as the file may have changed since.
    pub projects: HashMap<PathBuf, HomePicture>,
    /// By design id: asked for again when the design changes in Fusion.
    pub designs: HashMap<String, HomePicture>,
    /// How many times Home has shown, and whether it showed at the last pass.
    pub showings: u64,
    pub showing: bool,
    /// A project's, or a design's, picture is being found or made: one of each at a time.
    pub project_busy: bool,
    pub design_busy: bool,
    /// The pictures of files that are gone were dropped, once a session.
    pub pruned: bool,
    /// The model cards' pictures, by `model_picture_id`: each found or drawn once a session.
    pub models: HashMap<String, HomePicture>,
    /// A model's picture is being found or made: one at a time.
    pub model_busy: bool,
    /// The state's revision when every model shown had its picture looked up: none is looked
    /// for again until the state changes.
    pub models_scanned: Option<u64>,
}

/// What a model's picture is kept by (`PictureSource::Model`): the content id of a model of the
/// Models library or of the project (one picture for both), a bundled model's path with the app's
/// version (the app's models change with it); None for a box, which has no picture.
pub fn model_picture_id(model: &ModelRef) -> Option<String> {
    match model {
        ModelRef::Library { id } | ModelRef::Project { id } => Some(id.clone()),
        ModelRef::Bundled { path } => Some(format!("{path}@{}", env!("CARGO_PKG_VERSION"))),
        ModelRef::Box { .. } => None,
    }
}

/// The picture of a model of the Models library made of several meshes, or drawn in `finish` (its
/// material): what it is kept by (`PictureSource::Model`), and each mesh where the model's nodes
/// put it (`Node::placed_meshes`). Kept by the model, its look, and each mesh and where it is.
/// None for a model of one mesh and no material, or whose meshes are all boxes.
pub fn model_picture_parts(
    model: &ModelInfo,
    finish: Option<&Finish>,
) -> Option<(String, Vec<(ModelRef, Frame3)>)> {
    let look = match finish {
        Some(finish) => format!("{finish:?}"),
        None => model.appearance.clone().unwrap_or_default(),
    };
    let mut id = format!("model/{}/{look}", model.id);
    let mut parts = Vec::new();
    for (mesh, frame) in model.model.root.placed_meshes() {
        let drawn = mesh.source.clone();
        let Some(drawn_id) = model_picture_id(&drawn) else { continue };
        id.push_str(&format!("/{drawn_id}@{:?}{:?}", frame.origin, frame.columns()));
        parts.push((drawn, frame));
    }
    (parts.len() > 1 || (finish.is_some() && !parts.is_empty())).then_some((id, parts))
}

/// A tile's picture.
#[derive(Debug, Default, Clone)]
pub struct HomePicture {
    /// The latest, kept showing while a newer one is made.
    pub picture: Option<Picture>,
    /// What it was last found or made for: Home's showing for a project, when it changed for a
    /// design. None before it ever was.
    pub checked: Option<u64>,
    /// A design's: whether it was open in Fusion when it was asked for, and so drawn there.
    pub drawn: bool,
    /// Being found or made now.
    pub pending: bool,
    /// The last making failed: tried again at a later showing or listing.
    pub failed: bool,
}

impl HomePicture {
    /// Not found or made yet: its tile shows a placeholder until it is.
    pub fn waiting(&self) -> bool {
        self.picture.is_none() && (self.pending || self.checked.is_none())
    }
}
