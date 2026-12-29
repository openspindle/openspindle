//! Ways to resolve a diagnosis finding.

use openspindle_machine_contract::commands::MachineCommand;
use serde::{Deserialize, Serialize};

/// What diagnosis reads of the machine for more evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Inspection {
    Switches,
}

/// A way to resolve a finding, which a view carries out: a machine command, Reset, Stop, or an
/// inspection that reads more of the machine, after which the findings are tested again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Resolution {
    Command {
        label: String,
        command: MachineCommand,
        /// What to do once it went, which the view says then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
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
