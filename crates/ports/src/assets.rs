//! Bundled assets: the model files fixtures and beds are drawn with; how anything names a model
//! (`ModelRef`), and where its bytes come from (`ModelStore`).

use std::fmt;
use std::hash::Hash;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::BoxFuture;
use crate::project::WorkspaceDoc;

/// The key an asset source knows a model file by: a relative path under the source's root, such as
/// `"models/bed.glb"`, with `/` separators and never absolute or with `..`. A leading `/` (as the tool-library JSON stores `"/models/…"`) is dropped.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModelKey(pub String);

impl ModelKey {
    pub fn new(key: impl Into<String>) -> Self {
        let key = key.into();
        match key.strip_prefix('/') {
            Some(relative) => Self(relative.trim_start_matches('/').to_owned()),
            None => Self(key),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ModelKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub use openspindle_domain::models::model::ModelRef;

/// Why a model file could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    /// The key is not a relative path under the root (it is empty, absolute, or has `..`).
    #[error("“{0}” is not a model name")]
    InvalidKey(String),
    #[error("model “{0}” not found")]
    NotFound(String),
    #[error("could not read model “{key}”: {message}")]
    Io { key: String, message: String },
}

/// Where model files come from. Reading never blocks the caller.
pub trait AssetSource: Send + Sync {
    /// The model file's bytes (a GLB). Decoding is the caller's job (`mesh::decode_glb`).
    /// `key` is a [`ModelKey`]'s text.
    fn model(&self, key: &str) -> BoxFuture<'_, Result<Arc<[u8]>, AssetError>>;

    /// Any asset's bytes by key, such as a product picture (`images/….png`), encoded as it is
    /// stored. Decoding is the caller's job.
    fn bytes(&self, key: &str) -> BoxFuture<'_, Result<Arc<[u8]>, AssetError>> {
        self.model(key)
    }
}

/// Where every model's bytes (a GLB) come from, whatever names it: a bundled one from the assets,
/// one of the Models library from the library, one of the project's from `doc`. A box has no
/// file (`AssetError::NotFound`). Reading never blocks the caller; decoding is the caller's job.
pub trait ModelStore: Send + Sync {
    fn read(&self, doc: &WorkspaceDoc, model: &ModelRef) -> BoxFuture<'_, Result<Arc<[u8]>, AssetError>>;
}
