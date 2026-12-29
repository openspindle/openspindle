//! The device the app last connected to, so a launch can try
//! it again: last-device.json in the app's data folder, which both apps read and write.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fs::write_atomic;

/// Where a machine is: what the machine contract's `ConnectTargetSchema` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectTarget {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub struct LastDevice {
    file: PathBuf,
    remembered: Mutex<Option<ConnectTarget>>,
}

impl LastDevice {
    pub fn new(user_data: &Path) -> Self {
        Self { file: user_data.join("last-device.json"), remembered: Mutex::new(None) }
    }

    /// None when no device was connected yet, or the record is unreadable. Whatever version
    /// wrote the file, only whether `device` still reads matters; the machine checks the rest.
    pub fn read(&self) -> Option<ConnectTarget> {
        let stored: Value = serde_json::from_str(&fs::read_to_string(&self.file).ok()?).ok()?;
        let device: ConnectTarget = serde_json::from_value(stored.get("device")?.clone()).ok()?;
        *self.remembered.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(device.clone());
        Some(device)
    }

    /// Records a connected device; the file is written only when it is another device.
    pub fn remember(&self, device: &ConnectTarget) -> std::io::Result<()> {
        let mut remembered = self.remembered.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if remembered.as_ref() == Some(device) {
            return Ok(());
        }
        let contents = format!(
            "{}\n",
            serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "device": device }))
                .map_err(std::io::Error::other)?
        );
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(&self.file, contents.as_bytes())?;
        *remembered = Some(device.clone());
        Ok(())
    }
}
