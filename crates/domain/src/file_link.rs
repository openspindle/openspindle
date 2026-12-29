//! Where a kept file was loaded from on disk.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::utf16_length;
use serde::{Deserialize, Serialize};

use crate::primitives::check;

/// Where a file an operation keeps was loaded from on disk, to tell when the file there changed
/// and load it again: the path it was chosen at, and when it was last modified as loaded (ms
/// since the epoch). Kept with any source that keeps a file's contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileLink {
    pub path: String,
    pub modified_at: f64,
}

impl FileLink {
    /// The schema's checks; the messages stand in for zod's own.
    pub fn validate(&self) -> Result<(), Invalid> {
        let length = utf16_length(&self.path);
        check((1..=4096).contains(&length), "Use a path of 1 to 4096 characters.")?;
        check(
            self.modified_at.is_finite() && self.modified_at >= 0.0,
            "Use a modification time of 0 or later.",
        )
    }
}
