//! Machine diagnosis: what is wrong with the machine as its snapshot and its switches show it,
//! and the ways to resolve it, from the domain's diagnosis rules and the machine's machine definition.

use serde::{Deserialize, Serialize};

use crate::machine::{MachineCommand, MachineSnapshot, SwitchReport};

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FindingLevel {
    Error,
    Warning,
    Info,
}

/// What diagnosis reads of the machine for more evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Inspection {
    Switches,
}

/// A way to resolve a finding, which the view offers as a button: each is an explicit user
/// action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Resolution {
    Command {
        label: String,
        command: MachineCommand,
        /// What to do once it went, which the view says then.
        afterwards: Option<String>,
    },
    Reset {
        label: String,
    },
    Stop {
        label: String,
    },
    Inspect {
        label: String,
        inspection: Inspection,
    },
}

/// Something diagnosis found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub level: FindingLevel,
    pub title: String,
    pub detail: String,
    pub resolutions: Vec<Resolution>,
}

/// Diagnoses the machine. Cheap and pure: runs on the UI thread, sends nothing.
pub trait MachineDiagnosis: Send + Sync {
    fn diagnose(&self, snapshot: &MachineSnapshot, switches: Option<&SwitchReport>) -> Vec<Finding>;
}
