//! What kind of file a dialog asks for, and a linked file as it is on disk.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// A file dialog's filter: its name and the extensions it shows, without dots; no extensions
/// shows every file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self { name: name.into(), extensions: extensions.iter().map(|ext| (*ext).to_owned()).collect() }
    }

    /// Every file.
    pub fn any() -> Self {
        Self { name: "All files".to_owned(), extensions: Vec::new() }
    }
}

/// A file an operation keeps a copy of, as it is now where it was loaded from.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkedStatus {
    /// It is there: the SHA-256 of its contents (hex) and when it was last changed (ms since
    /// the Unix epoch).
    Found {
        sha256: String,
        modified_at: f64,
    },
    Missing,
    Unreadable {
        reason: String,
    },
}

/// A linked file read again.
#[derive(Clone, PartialEq)]
pub struct LinkedRead {
    pub name: String,
    pub bytes: Arc<[u8]>,
    /// When it was last changed, ms since the Unix epoch.
    pub modified_at: f64,
}

impl std::fmt::Debug for LinkedRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkedRead")
            .field("name", &self.name)
            .field("bytes", &self.bytes.len())
            .field("modified_at", &self.modified_at)
            .finish()
    }
}
