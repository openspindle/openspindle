//! The pictures kept in the data folder (`host::pictures`): Home's tiles' and the models'.

use std::path::Path;
use std::sync::Arc;

use openspindle_host::pictures::{Found, PictureStore, Source};
use openspindle_ports::host::{Picture, PictureLookup, PictureSource};
use openspindle_ports::{BoxFuture, HostError, PictureCache};

pub struct HostPictures {
    store: Arc<PictureStore>,
}

impl HostPictures {
    pub fn new(user_data: &Path) -> Self {
        Self { store: Arc::new(PictureStore::new(user_data)) }
    }

    /// Runs `work` on the store off the runtime's threads.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&PictureStore) -> std::io::Result<T> + Send + 'static,
    ) -> Result<T, HostError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || work(&store))
            .await
            .map_err(|error| HostError::NotAvailable(error.to_string()))?
            .map_err(|error| HostError::Io { path: "pictures".into(), message: error.to_string() })
    }
}

fn source(source: &PictureSource) -> Source<'_> {
    match source {
        PictureSource::Project(path) => Source::Project(path),
        PictureSource::FusionDocument { id, updated_at, size } => {
            Source::Design { id, updated_at: *updated_at, size: *size }
        }
        PictureSource::Model { id } => Source::Model { id },
    }
}

impl PictureCache for HostPictures {
    fn lookup(&self, of: PictureSource) -> BoxFuture<'_, Result<PictureLookup, HostError>> {
        Box::pin(async move {
            let found = self.blocking(move |store| store.lookup(source(&of))).await?;
            Ok(match found {
                Found::Kept { stamp, light, dark } => {
                    PictureLookup::Kept(Picture { stamp, light: light.into(), dark: dark.map(Arc::from) })
                }
                Found::Missing { stamp } => PictureLookup::Missing { stamp },
                Found::Gone => PictureLookup::Gone,
            })
        })
    }

    fn keep(&self, of: PictureSource, picture: Picture) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            self.blocking(move |store| {
                store.keep(source(&of), &picture.stamp, &picture.light, picture.dark.as_deref())
            })
            .await
        })
    }

    fn prune(&self) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move { self.blocking(PictureStore::prune).await })
    }
}
