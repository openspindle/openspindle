//! The recent exchange with the machine (the controller's protocol trace), for Help › Export
//! Protocol Trace. Program contents never enter it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TraceDirection {
    Sent,
    Received,
    Note,
}

impl TraceDirection {
    /// The mark an exported trace puts before the entry.
    pub fn mark(self) -> &'static str {
        match self {
            Self::Sent => "→",
            Self::Received => "←",
            Self::Note => "•",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceEntry {
    pub at: u64,
    pub direction: TraceDirection,
    pub text: String,
}
