//! What blocks generating a 3D probing's NC, and where it is best started.

use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::diagnostics::Issue;
use crate::geometry::frame::Vec2;
use crate::geometry::rotation::round_nm;
use crate::probing::placement::{PlacementContext, PlacementFailure, placement_height, resolve_placement};
use crate::probing::probe::OriginPlan;
use openspindle_nc::numbers::round_millimetres;

use super::params::{
    OriginParams, OriginSpecs, OriginStrategy, Probe3dCorner, corner_inward, origin_params_issues,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OriginIssueCode {
    // Parameters
    InvalidParameters,
    // Anchor placement against the setup's anchors
    AnchorSnapshotMissing,
    AnchorUnavailable,
    AnchorPointOutOfRange,
}

impl OriginIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParameters => "invalid-parameters",
            Self::AnchorSnapshotMissing => "anchor-snapshot-missing",
            Self::AnchorUnavailable => "anchor-unavailable",
            Self::AnchorPointOutOfRange => "anchor-point-out-of-range",
        }
    }
}

impl From<OriginIssueCode> for String {
    fn from(code: OriginIssueCode) -> Self {
        code.as_str().to_owned()
    }
}

/// What blocks generating a 3D probing's NC; the compiler reports it.
pub type OriginIssue = Issue<OriginIssueCode>;

/// Parameters and start that generation can render, or what blocks it.
pub type PlannedOrigin = Result<OriginPlan, Vec<OriginIssue>>;

fn probe_error(code: OriginIssueCode, message: impl Into<Reason>) -> OriginIssue {
    Issue::error(code, message)
}

/// Everything that prevents generating NC: the parameters, within the ranges of the machine's
/// 3D probe (`parameters`), then the anchored start.
pub fn plan_origin(
    params: &OriginParams,
    plate: &PlacementContext<'_>,
    parameters: &OriginSpecs,
) -> PlannedOrigin {
    let issues = origin_params_issues(params, parameters);
    if !issues.is_empty() {
        return Err(issues
            .into_iter()
            .map(|message| probe_error(OriginIssueCode::InvalidParameters, message))
            .collect());
    }
    let height =
        placement_height(&params.placement).map(|on_table| round_millimetres(on_table - plate.work_origin_z));
    let start = resolve_placement(&params.placement, plate, None)
        .map_err(|failure| vec![placement_issue(failure)])?;
    Ok(OriginPlan { params: params.clone(), start, height })
}

/// Where the probe is best started from what the routine finds, which positioning it says: half
/// the distance in from an outside corner, over its top, as far out over the top from an inside
/// corner, and over the middle of a pocket or boss.
pub fn origin_start_offset(routine: OriginStrategy, corner: Probe3dCorner, distance: Vec2) -> Vec2 {
    let [in_x, in_y] = corner_inward(corner);
    let [half_x, half_y] = distance.map(|value| round_nm(value / 2.0));
    match routine {
        OriginStrategy::OutsideCorner => [in_x * half_x, in_y * half_y],
        OriginStrategy::InsideCorner => [-in_x * half_x, -in_y * half_y],
        _ => [0.0, 0.0],
    }
}

fn placement_issue(failure: PlacementFailure) -> OriginIssue {
    match failure {
        PlacementFailure::AnchorSnapshotMissing => {
            probe_error(OriginIssueCode::AnchorSnapshotMissing, "This setup's machine has no anchors.")
        }
        PlacementFailure::AnchorUnavailable => {
            probe_error(OriginIssueCode::AnchorUnavailable, "The selected probe anchor is unavailable.")
        }
        PlacementFailure::OutOfRange => probe_error(
            OriginIssueCode::AnchorPointOutOfRange,
            "The anchored start exceeds the supported coordinate range.",
        ),
    }
}
