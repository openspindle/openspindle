//! What blocks generating a grid's NC, and where it starts.

use crate::geometry::rect::rect_at;
use crate::probing::parameters::ranged_issues;
use crate::probing::placement::{PlacementContext, PlacementFailure, ProbeStart, resolve_placement};
use crate::probing::probe::ProbingPlan;

use super::issues::{GridIssue, GridIssueCode, grid_error};
use super::params::{GridParams, GridSpecs};

/// Parameters and grid start that generation can render, or what blocks it.
pub type PlannedGrid = Result<ProbingPlan<GridParams>, Vec<GridIssue>>;

/// Everything that prevents generating NC: the parameters, within the ranges of the machine's
/// probe (`parameters`), and the grid start.
pub fn plan_grid(params: &GridParams, plate: &PlacementContext<'_>, parameters: &GridSpecs) -> PlannedGrid {
    let params = check_grid_params(params, parameters)?;
    let start = grid_start(&params, plate)?;
    Ok(ProbingPlan { params, start })
}

fn placement_issue(failure: PlacementFailure) -> GridIssue {
    match failure {
        PlacementFailure::AnchorSnapshotMissing => {
            grid_error(GridIssueCode::AnchorSnapshotMissing, "This setup's machine has no anchors.")
        }
        PlacementFailure::AnchorUnavailable => {
            grid_error(GridIssueCode::AnchorUnavailable, "The selected probe anchor is unavailable.")
        }
        PlacementFailure::OutOfRange => grid_error(
            GridIssueCode::AnchorGridOutOfRange,
            "The anchored probe grid exceeds the supported coordinate range.",
        ),
    }
}

/// The parameters within the ranges the method gives them (`parameters`), or why not.
pub fn check_grid_params(params: &GridParams, parameters: &GridSpecs) -> Result<GridParams, Vec<GridIssue>> {
    let issues = ranged_issues(params, parameters);
    if issues.is_empty() {
        return Ok(params.clone());
    }
    Err(issues.into_iter().map(|message| grid_error(GridIssueCode::InvalidParameters, message)).collect())
}

/// Where the grid starts on the machine, with all of it in the supported range, or why not.
pub fn grid_start(params: &GridParams, plate: &PlacementContext<'_>) -> Result<ProbeStart, Vec<GridIssue>> {
    resolve_placement(&params.placement, plate, Some(rect_at([0.0, 0.0], params.size)))
        .map_err(|failure| vec![placement_issue(failure)])
}
