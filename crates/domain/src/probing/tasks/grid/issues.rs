//! What blocks generating a grid's NC.

use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::diagnostics::Issue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GridIssueCode {
    // Parameters, within the ranges the method gives them on the machine
    InvalidParameters,
    // Anchor placement against the setup's anchors
    AnchorSnapshotMissing,
    AnchorUnavailable,
    AnchorGridOutOfRange,
}

impl GridIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParameters => "invalid-parameters",
            Self::AnchorSnapshotMissing => "anchor-snapshot-missing",
            Self::AnchorUnavailable => "anchor-unavailable",
            Self::AnchorGridOutOfRange => "anchor-grid-out-of-range",
        }
    }
}

impl From<GridIssueCode> for String {
    fn from(code: GridIssueCode) -> Self {
        code.as_str().to_owned()
    }
}

/// What blocks generating a grid's NC; the compiler reports it.
pub type GridIssue = Issue<GridIssueCode>;

pub fn grid_error(code: GridIssueCode, message: impl Into<Reason>) -> GridIssue {
    Issue::error(code, message)
}
