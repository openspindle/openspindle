//! The stored tool and material libraries, each a file in the data folder
//! (`storage/tools.json`, `storage/materials.json`). Nothing stored reads
//! as the library's default: an empty one, which leaves the starter one, or the starter materials; a file that cannot be read is kept as a backup first, said as a load issue, and the
//! starter library stays.

use openspindle_host::storage::{STORAGE_MAX_BYTES, StorageKey};
use openspindle_ports::HostError;
use openspindle_ports::host::{LoadIssue, Loaded, StoredDoc};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::storage::HostStorage;

/// The library stored under `key` (the `doc` of the load issues, `what` in their messages).
pub(super) async fn load<T: DeserializeOwned + Default>(
    storage: &HostStorage,
    key: StorageKey,
    doc: StoredDoc,
    what: &str,
) -> Result<Loaded<T>, HostError> {
    let service = storage.service();
    let io = |error: std::io::Error| HostError::Io { path: storage.file(key), message: error.to_string() };
    let read = match service.read(key).await.map_err(io)? {
        None => Ok(T::default()),
        Some(text) if text.len() > STORAGE_MAX_BYTES => Err("It is too large to read.".to_owned()),
        Some(text) => serde_json::from_str::<T>(&text).map_err(|error| error.to_string()),
    };
    match read {
        Ok(data) => Ok(Loaded { data, issues: Vec::new() }),
        Err(problem) => {
            let backup = service.backup(key).await.map_err(io)?;
            let issue = LoadIssue {
                doc,
                message: format!("The {what} could not be read: {problem}"),
                backup: backup.map(|backup| backup.location),
            };
            storage.note(issue.clone());
            Ok(Loaded { data: T::default(), issues: vec![issue] })
        }
    }
}

/// Writes `library` as a whole under `key`.
pub(super) async fn save<T: Serialize>(
    storage: &HostStorage,
    key: StorageKey,
    library: T,
    what: &str,
) -> Result<(), HostError> {
    let text = serde_json::to_string(&library)
        .map_err(|error| HostError::Format(format!("The {what} could not be written: {error}")))?;
    storage
        .service()
        .write(key, text)
        .await
        .map_err(|error| HostError::Io { path: storage.file(key), message: error.to_string() })
}
