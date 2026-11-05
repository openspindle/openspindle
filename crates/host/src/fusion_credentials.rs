//! The Fusion connection's token between app sessions: fusion-credentials.json in the app's data
//! folder, readable and writable by this user only. Not the system's key store: macOS ties a
//! Keychain item to the app's code signature, so every new build asked for access at launch. The
//! token only pairs the app with the add-in on this machine (loopback); a file is enough.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs::write_atomic;
use crate::fusion::FusionCredentials;

const FILE: &str = "fusion-credentials.json";

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    token: String,
}

/// The token in a file of the app's data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCredentials {
    file: PathBuf,
}

impl FileCredentials {
    pub fn new(user_data: &Path) -> Self {
        Self { file: user_data.join(FILE) }
    }

    fn write(&self, token: &str) -> std::io::Result<()> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        let contents = serde_json::to_string(&Stored { version: 1, token: token.to_owned() })
            .map_err(std::io::Error::other)?;
        write_atomic(&self.file, contents.as_bytes())?;
        only_this_user(&self.file)
    }
}

impl FusionCredentials for FileCredentials {
    /// The kept token; None without one, or when the file cannot be read. The service takes
    /// only a well-formed token.
    fn load(&self) -> Option<String> {
        let stored: Stored = serde_json::from_str(&fs::read_to_string(&self.file).ok()?).ok()?;
        Some(stored.token)
    }

    fn save(&self, token: &str) -> bool {
        self.write(token).is_ok()
    }

    fn clear(&self) {
        // Nothing kept leaves nothing to forget.
        let _ = fs::remove_file(&self.file);
    }
}

#[cfg(unix)]
fn only_this_user(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o600))
}

/// Windows' data folder is the user's own already.
#[cfg(not(unix))]
fn only_this_user(_file: &Path) -> std::io::Result<()> {
    Ok(())
}
