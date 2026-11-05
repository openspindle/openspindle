//! PCB conversion with pcb2gcode.

use openspindle_reasons::ParamIssue;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// A Gerber or drill file to convert.
#[derive(Clone, PartialEq, Eq)]
pub struct PcbFile {
    /// What it is converted as: "front", "back", "front-mask", "back-mask", "outline" or "drill".
    pub role: String,
    pub name: String,
    pub bytes: Arc<[u8]>,
}

impl std::fmt::Debug for PcbFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcbFile")
            .field("role", &self.role)
            .field("name", &self.name)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// What to convert, and the settings pcb2gcode runs with: each by its parameter id, a number,
/// a flag or an option's value.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbRequest {
    pub files: Vec<PcbFile>,
    pub parameters: serde_json::Map<String, serde_json::Value>,
}

/// One program the conversion made (isolation, drilling, outline).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcbProgram {
    pub name: String,
    pub nc: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcbResult {
    pub programs: Vec<PcbProgram>,
    /// What pcb2gcode said.
    pub log: String,
    /// What the conversion warns about, a sentence each.
    pub warnings: Vec<String>,
}

/// Why a conversion made nothing.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PcbFailure {
    #[error("Generation cancelled.")]
    Cancelled,
    /// The request is not one the converter takes; `slots` are the tool slots ("T1") of a
    /// program that used more than one.
    #[error("{message}")]
    Input { message: String, slots: Vec<String> },
    /// A parameter's value is not one the converter takes.
    #[error("{0:?}")]
    Parameter(ParamIssue),
    /// pcb2gcode is not set up, or did not start.
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

/// Whether pcb2gcode is ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PcbState {
    Ready,
    /// It is missing or does not run; the message says what to do.
    SetupNeeded,
    #[default]
    Unknown,
}

/// pcb2gcode's status as Settings › PCB shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcbStatus {
    pub executable: Option<String>,
    pub state: PcbState,
    /// pcb2gcode's version while it is ready, else what to do.
    pub message: String,
}
