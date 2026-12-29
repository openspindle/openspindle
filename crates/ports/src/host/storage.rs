//! The stored libraries: tools, materials and device profiles, each loaded with what
//! could not be read.

use serde::{Deserialize, Serialize};

pub use crate::project::Profiles;
use crate::project::Tool;
pub use crate::project::composition::MaterialLibrary;

/// The stored documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StoredDoc {
    ToolLibrary,
    MaterialLibrary,
    DeviceProfiles,
}

/// Something a load could not read, and where the unreadable copy was kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadIssue {
    pub doc: StoredDoc,
    pub message: String,
    /// The backup's path, in words the user can follow.
    pub backup: Option<String>,
}

/// What a load read, and what it could not.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded<T> {
    pub data: T,
    pub issues: Vec<LoadIssue>,
}

/// The app's tool library: the tools new projects can use, and the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolLibrary {
    pub tools: Vec<Tool>,
    pub default_tool: Option<String>,
}

/// A packaged tool catalog (assets/tool-libraries): its tools, read-only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolCatalog {
    pub id: String,
    pub name: String,
    pub tools: Vec<Tool>,
}

/// The packaged catalogs, and what could not be read (a failed catalog leaves the others).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolCatalogs {
    pub catalogs: Vec<ToolCatalog>,
    pub error: Option<String>,
}

/// A tool the tool library lists: the project's own or a catalog's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub tool: Tool,
    /// The catalog it is unchanged from (read-only); None for the user's own.
    pub catalog: Option<String>,
}

/// A tool library file read: the tools to add, how many were already in the library, and notes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolImport {
    pub tools: Vec<Tool>,
    pub skipped: usize,
    pub warnings: Vec<String>,
}
