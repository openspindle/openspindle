//! Tools: a tool of the library (the domain's), a setup's tool table, and the bindings of tool
//! numbers to library tools. Tools are data: nothing here names a tool or a brand.

use serde::{Deserialize, Serialize};

pub use openspindle_domain::tools::tool::{
    CuttingPreset, Handedness, ProbeProfile, ProbeTouch, Tool, ToolGeometry, ToolHolder, ToolKind,
    ToolPostProcess, ToolSegment, ToolShaft, ToolSource, ToolSourceFormat, ToolSourceUnit,
};

use super::OperationId;

/// A library tool meant for one of an operation's own tool numbers (None: its only tool).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBinding {
    pub number: Option<i64>,
    pub tool: String,
}

/// Which of the setup's T numbers one of an operation's own tool numbers runs as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ToolNumberBinding {
    /// The operation's own number (None: its only tool).
    pub local: Option<i64>,
    /// The setup's T number it runs as; None until it has one.
    pub setup: Option<i64>,
}

/// One entry of a setup's tool table: its T number, the library tool it holds, and the
/// operations that use it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupToolOutline {
    pub number: Option<i64>,
    /// The library tool's id; None when none is assigned.
    pub tool: Option<String>,
    /// The library tool's name, when it is in the library.
    pub name: Option<String>,
    pub used_by: Vec<OperationId>,
    /// The firmware's probe slot, which only a probe fills and which keeps its number.
    #[serde(default)]
    pub probe_slot: bool,
}
