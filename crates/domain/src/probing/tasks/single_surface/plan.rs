//! What blocks generating a touch-off's NC.

use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::diagnostics::{Issue, Severity, issue_of};
use crate::probing::parameters::ranged_issues;
use crate::probing::placement::{PlacementContext, PlacementFailure, resolve_placement};
use crate::probing::probe::ProbingPlan;

use super::params::{SingleSurfaceParams, SingleSurfaceSpecs};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SingleSurfaceIssueCode {
    // Parameters
    InvalidParameters,
    // Anchor placement against the setup's anchors
    AnchorSnapshotMissing,
    AnchorUnavailable,
    AnchorPointOutOfRange,
}

impl SingleSurfaceIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParameters => "invalid-parameters",
            Self::AnchorSnapshotMissing => "anchor-snapshot-missing",
            Self::AnchorUnavailable => "anchor-unavailable",
            Self::AnchorPointOutOfRange => "anchor-point-out-of-range",
        }
    }
}

impl From<SingleSurfaceIssueCode> for String {
    fn from(code: SingleSurfaceIssueCode) -> Self {
        code.as_str().to_owned()
    }
}

/// What blocks generating a touch-off's NC; the compiler reports it.
pub type SingleSurfaceIssue = Issue<SingleSurfaceIssueCode>;

/// Parameters and touch point that generation can render, or what blocks it.
pub type PlannedSingleSurface = Result<ProbingPlan<SingleSurfaceParams>, Vec<SingleSurfaceIssue>>;

fn z_height_error(code: SingleSurfaceIssueCode, message: impl Into<Reason>) -> SingleSurfaceIssue {
    issue_of(Severity::Error)(code, message.into(), None)
}

/// Everything that prevents generating NC: the parameters, within the ranges of the machine's
/// probe (`parameters`), then the anchored touch point.
pub fn plan_single_surface(
    params: &SingleSurfaceParams,
    plate: &PlacementContext<'_>,
    parameters: &SingleSurfaceSpecs,
) -> PlannedSingleSurface {
    let issues = ranged_issues(params, parameters);
    if !issues.is_empty() {
        return Err(issues
            .into_iter()
            .map(|message| z_height_error(SingleSurfaceIssueCode::InvalidParameters, message))
            .collect());
    }
    let start = resolve_placement(&params.placement, plate, None)
        .map_err(|failure| vec![placement_issue(failure)])?;
    Ok(ProbingPlan { params: params.clone(), start })
}

fn placement_issue(failure: PlacementFailure) -> SingleSurfaceIssue {
    match failure {
        PlacementFailure::AnchorSnapshotMissing => z_height_error(
            SingleSurfaceIssueCode::AnchorSnapshotMissing,
            "This setup's machine has no anchors.",
        ),
        PlacementFailure::AnchorUnavailable => z_height_error(
            SingleSurfaceIssueCode::AnchorUnavailable,
            "The selected probe anchor is unavailable.",
        ),
        PlacementFailure::OutOfRange => z_height_error(
            SingleSurfaceIssueCode::AnchorPointOutOfRange,
            "The anchored probe point exceeds the supported coordinate range.",
        ),
    }
}
