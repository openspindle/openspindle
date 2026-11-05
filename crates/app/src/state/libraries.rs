//! The stored libraries (tools, materials) and device profiles, once loaded, and what they could not
//! read.

use std::sync::Arc;

use openspindle_ports::Profiles;
use openspindle_ports::host::{LoadIssue, MaterialLibrary, ProfilesOutline, ToolLibrary};

#[derive(Clone, Debug, Default)]
pub struct LibrariesView {
    pub tools: Option<ToolLibrary>,
    /// The Materials library, once read: each change is a new `Arc`, which the scene is kept by.
    pub materials: Option<Arc<MaterialLibrary>>,
    pub profiles: Option<Profiles>,
    /// The machine profiles as the Machine page reads them.
    pub profile_outline: Option<Arc<ProfilesOutline>>,
    pub issues: Vec<LoadIssue>,
}
