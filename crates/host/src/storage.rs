use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::fs::{iso_utc, missing, now_ms, write_atomic};

/// Every persisted store (`STORAGE_KEYS`). Each is one versioned JSON document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageKey {
    Tools,
    Materials,
    Profiles,
}

impl StorageKey {
    pub const ALL: [Self; 3] = [Self::Tools, Self::Materials, Self::Profiles];

    pub fn name(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::Materials => "materials",
            Self::Profiles => "profiles",
        }
    }
}

/// Upper bound for one stored document.
pub const STORAGE_MAX_BYTES: usize = 512 * 1024 * 1024;

const BACKUPS_PER_STORE: usize = 10;

/// Where a backup went, in words the user can follow: its file path.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupResult {
    pub location: String,
}

/// Stores each document as a JSON file in the app's data folder, written atomically, with
/// timestamped backups before anything destructive. Changes to one document run one at a
/// time, so a slow write never lands after a newer one.
pub struct StorageService {
    directory: PathBuf,
    backups: PathBuf,
    queues: HashMap<StorageKey, Arc<Mutex<()>>>,
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

impl StorageService {
    pub fn new(root: &Path) -> Self {
        Self {
            directory: root.join("storage"),
            backups: root.join("backups"),
            queues: StorageKey::ALL.into_iter().map(|key| (key, Arc::new(Mutex::new(())))).collect(),
        }
    }

    fn file(&self, key: StorageKey) -> PathBuf {
        self.directory.join(format!("{}.json", key.name()))
    }

    fn queue(&self, key: StorageKey) -> Arc<Mutex<()>> {
        self.queues[&key].clone()
    }

    /// Settles once every queued change has finished (before quitting).
    pub async fn idle(&self) {
        for key in StorageKey::ALL {
            let _turn = self.queue(key).lock_owned().await;
        }
    }

    pub async fn read(&self, key: StorageKey) -> io::Result<Option<String>> {
        match tokio::fs::read_to_string(self.file(key)).await {
            Ok(text) => Ok(Some(text)),
            Err(error) if missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn write(&self, key: StorageKey, value: String) -> io::Result<()> {
        let _turn = self.queue(key).lock_owned().await;
        let (directory, file) = (self.directory.clone(), self.file(key));
        blocking(move || {
            std::fs::create_dir_all(&directory)?;
            write_atomic(&file, value.as_bytes())
        })
        .await
    }

    pub async fn remove(&self, key: StorageKey) -> io::Result<()> {
        let _turn = self.queue(key).lock_owned().await;
        match tokio::fs::remove_file(self.file(key)).await {
            Err(error) if !missing(&error) => Err(error),
            _ => Ok(()),
        }
    }

    /// Keeps a copy of the stored document; None when nothing was stored.
    pub async fn backup(&self, key: StorageKey) -> io::Result<Option<BackupResult>> {
        let _turn = self.queue(key).lock_owned().await;
        let (backups, file) = (self.backups.clone(), self.file(key));
        blocking(move || {
            std::fs::create_dir_all(&backups)?;
            let stamp = iso_utc(now_ms()).replace([':', '.'], "-");
            let target = backups.join(format!("{}-{stamp}.json", key.name()));
            match std::fs::copy(&file, &target) {
                Err(error) if missing(&error) => return Ok(None),
                result => result?,
            };
            prune(&backups, key)?;
            Ok(Some(BackupResult { location: target.display().to_string() }))
        })
        .await
    }
}

fn prune(backups: &Path, key: StorageKey) -> io::Result<()> {
    let prefix = format!("{}-", key.name());
    let mut names: Vec<String> = std::fs::read_dir(backups)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix) && name.ends_with(".json"))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    for name in names.into_iter().skip(BACKUPS_PER_STORE) {
        let _ = std::fs::remove_file(backups.join(name));
    }
    Ok(())
}
