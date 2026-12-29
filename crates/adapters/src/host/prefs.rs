//! The UI's preferences (theme, panels, rapids, fonts and the rest of `UiPrefs`):
//! preferences.json in the data folder, versioned: a file of another version is refused. The file
//! is read and written off the UI thread, the latest save last.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openspindle_host::fs::write_atomic;
use openspindle_ports::{BoxFuture, PreferencesStore, PrefsError, UiPrefs};
use serde_json::Value;

const FILE: &str = "preferences.json";
const VERSION: u64 = 3;

pub struct HostPrefs {
    file: PathBuf,
    /// The saves asked for, and the last one written: an older save never overwrites a newer.
    saves: Arc<Mutex<(u64, u64)>>,
}

impl HostPrefs {
    pub fn new(user_data: &Path) -> Self {
        Self { file: user_data.join(FILE), saves: Arc::new(Mutex::new((0, 0))) }
    }
}

impl PreferencesStore for HostPrefs {
    fn load(&self) -> BoxFuture<'_, Result<UiPrefs, PrefsError>> {
        let file = self.file.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || read(&file))
                .await
                .map_err(|error| PrefsError::Io(error.to_string()))?
        })
    }

    fn save(&self, prefs: UiPrefs) -> BoxFuture<'_, Result<(), PrefsError>> {
        let file = self.file.clone();
        let saves = self.saves.clone();
        let save = {
            let mut saves = saves.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            saves.0 += 1;
            saves.0
        };
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut saves = saves.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if save < saves.1 {
                    return Ok(());
                }
                write(&file, &prefs)?;
                saves.1 = save;
                Ok(())
            })
            .await
            .map_err(|error| PrefsError::Io(error.to_string()))?
        })
    }
}

/// The stored preferences, or the defaults when none are stored yet.
fn read(file: &Path) -> Result<UiPrefs, PrefsError> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(UiPrefs::default()),
        Err(error) => return Err(PrefsError::Io(format!("{}: {error}", file.display()))),
    };
    let mut stored: Value =
        serde_json::from_str(&text).map_err(|error| PrefsError::Format(error.to_string()))?;
    let version = stored.as_object_mut().and_then(|object| object.remove("version"));
    if version != Some(Value::from(VERSION)) {
        return Err(PrefsError::Format("they were saved by another version of OpenSpindle".to_owned()));
    }
    serde_json::from_value(stored).map_err(|error| PrefsError::Format(error.to_string()))
}

fn write(file: &Path, prefs: &UiPrefs) -> Result<(), PrefsError> {
    let io = |error: std::io::Error| PrefsError::Io(format!("{}: {error}", file.display()));
    let mut stored = serde_json::to_value(prefs).map_err(|error| PrefsError::Format(error.to_string()))?;
    if let Some(object) = stored.as_object_mut() {
        object.insert("version".into(), VERSION.into());
    }
    let text =
        serde_json::to_string_pretty(&stored).map_err(|error| PrefsError::Format(error.to_string()))?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    write_atomic(file, format!("{text}\n").as_bytes()).map_err(io)
}
