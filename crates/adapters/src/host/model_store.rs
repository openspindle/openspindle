//! Every model's bytes, whatever names it (`ModelStore`): a bundled model from the assets, one of
//! the Models library from the library, one of the project's from the document's own models.

use std::sync::Arc;

use openspindle_ports::{AssetError, AssetSource, BoxFuture, ModelKey, ModelRef, ModelStore, WorkspaceDoc};

use super::models::HostModels;
use crate::workspace::domain_doc;

/// The model store over the assets, the Models library and the domain's documents.
#[derive(Clone)]
pub struct DomainModelStore {
    assets: Arc<dyn AssetSource>,
    library: HostModels,
}

impl DomainModelStore {
    pub fn new(assets: Arc<dyn AssetSource>, library: HostModels) -> Self {
        Self { assets, library }
    }
}

impl ModelStore for DomainModelStore {
    fn read(&self, doc: &WorkspaceDoc, model: &ModelRef) -> BoxFuture<'_, Result<Arc<[u8]>, AssetError>> {
        let model = model.clone();
        // The project's models are the document's, read now: the document may be gone later. A
        // model of the Models library the project has too (the same id, the same mesh) is read
        // from the project.
        let held = model
            .model_id()
            .and_then(|id| domain_doc(doc)?.state.models.get(id))
            .map(|held| held.glb.clone());
        Box::pin(async move {
            match (&model, held) {
                (_, Some(bytes)) => Ok(bytes),
                (ModelRef::Bundled { path }, _) => {
                    self.assets.model(ModelKey::new(path.as_str()).as_str()).await
                }
                (ModelRef::Library { id }, _) => match self.library.mesh(id).await {
                    Ok(Some(bytes)) => Ok(bytes),
                    Ok(None) => Err(AssetError::NotFound(model.to_string())),
                    Err(error) => Err(AssetError::Io { key: model.to_string(), message: error.to_string() }),
                },
                _ => Err(AssetError::NotFound(model.to_string())),
            }
        })
    }
}
