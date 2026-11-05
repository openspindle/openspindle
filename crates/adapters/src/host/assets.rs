//! The bundled assets (models, tool libraries, images): files read from the assets folder.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use openspindle_ports::{AssetError, AssetSource, BoxFuture};

/// Reads `<root>/<key>` with tokio's file IO, and keeps what it read for the next ask. Keys are
/// relative paths such as `models/makera-z1-bed.glb`.
#[derive(Debug)]
pub struct AssetDir {
    root: PathBuf,
    cache: Mutex<HashMap<String, Arc<[u8]>>>,
}

impl AssetDir {
    /// `root` is the app's `assets` directory.
    pub fn new(root: PathBuf) -> Self {
        Self { root, cache: Mutex::new(HashMap::new()) }
    }

    fn cached(&self, key: &str) -> Option<Arc<[u8]>> {
        self.cache.lock().ok()?.get(key).cloned()
    }
}

/// A key is a relative path of plain names joined by `/`: none empty, `.`, `..` or hidden.
fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains(['\\', '\0', ':'])
        && key.split('/').all(|part| !part.is_empty() && !part.starts_with('.'))
}

impl AssetSource for AssetDir {
    fn model(&self, key: &str) -> BoxFuture<'_, Result<Arc<[u8]>, AssetError>> {
        let key = key.to_owned();
        Box::pin(async move {
            if !valid_key(&key) {
                return Err(AssetError::InvalidKey(key));
            }
            if let Some(bytes) = self.cached(&key) {
                return Ok(bytes);
            }
            let path = key.split('/').fold(self.root.clone(), |path, part| path.join(part));
            let bytes: Arc<[u8]> = match tokio::fs::read(&path).await {
                Ok(bytes) => bytes.into(),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    log::warn!("model {key} not found at {}", path.display());
                    return Err(AssetError::NotFound(key));
                }
                Err(error) => return Err(AssetError::Io { key, message: error.to_string() }),
            };
            if let Ok(mut cache) = self.cache.lock() {
                cache.insert(key, bytes.clone());
            }
            Ok(bytes)
        })
    }
}
