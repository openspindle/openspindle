//! Pictures the app keeps in its data folder: for Home's tiles, a project's, drawn once per change
//! of its file, and a Autodesk Fusion design's thumbnail, once per change of the design; for model
//! cards, a model's, drawn once per model.

use std::path::PathBuf;
use std::sync::Arc;

use crate::Millis;

/// What a kept picture is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PictureSource {
    /// A project file: kept by its path, its size and when it last changed.
    Project(PathBuf),
    /// An Autodesk Fusion design (`FusionDocument::id`): kept by when it last changed in Fusion,
    /// and, for a design open in Fusion, by the pixels it is drawn at (`size`); a closed one's is
    /// its stored thumbnail, at its own size.
    FusionDocument { id: String, updated_at: Millis, size: Option<[u32; 2]> },
    /// A model, by what tells its content apart (`id`): the content id of a model of the Models
    /// library or of a project, a bundled model's path with the app's version; for a fixture of
    /// parts, its parts' ids where each is, at its slide's default opening. Its picture never
    /// changes, so it is drawn once.
    Model { id: String },
}

/// A picture as PNG: the light theme's, and the dark theme's when it has one of its own.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// Which version of its source it shows: what tells it from the picture before it.
    pub stamp: String,
    pub light: Arc<[u8]>,
    pub dark: Option<Arc<[u8]>>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("stamp", &self.stamp)
            .field("light", &self.light.len())
            .field("dark", &self.dark.as_ref().map(|dark| dark.len()))
            .finish()
    }
}

/// What the cache has of a source as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureLookup {
    /// The picture kept for it.
    Kept(Picture),
    /// None is kept for it as it is now: one made now is kept with `stamp`.
    Missing { stamp: String },
    /// It is gone: a project file no longer there.
    Gone,
}
