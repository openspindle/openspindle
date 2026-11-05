//! What blocks generating an outline's NC, and what it traces.

use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::compile::cutting_bounds::{ToolpathBounds, ToolpathBoundsResult};
use crate::diagnostics::Issue;
use crate::primitives::plural;
use crate::probing::parameters::ranged_issues;
use crate::setup::item_edges::ItemEdge;

use super::params::{OutlineParams, OutlineSpecs, OutlineTarget, outline_target};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutlineIssueCode {
    InvalidParameters,
    NothingToTrace,
    NoEdges,
    EdgeMissing,
}

impl OutlineIssueCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParameters => "invalid-parameters",
            Self::NothingToTrace => "nothing-to-trace",
            Self::NoEdges => "no-edges",
            Self::EdgeMissing => "edge-missing",
        }
    }
}

impl From<OutlineIssueCode> for String {
    fn from(code: OutlineIssueCode) -> Self {
        code.as_str().to_owned()
    }
}

/// What blocks generating an outline's NC; the compiler reports it.
pub type OutlineIssue = Issue<OutlineIssueCode>;

/// What a planned outline traces: a rectangle in work coordinates, or edges on the bed.
#[derive(Debug, Clone, PartialEq)]
pub enum PlannedTrace {
    Toolpath { bounds: ToolpathBounds },
    Edges { edges: Vec<ItemEdge> },
}

/// Parameters and trace that generation can render.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinePlan {
    pub params: OutlineParams,
    pub trace: PlannedTrace,
}

/// Parameters and trace that generation can render, or what blocks it.
pub type PlannedOutline = Result<OutlinePlan, Vec<OutlineIssue>>;

/// What an outline is traced from: the setup's toolpath bounds, and its items' edges, each
/// measured only when read.
#[derive(Clone, Copy)]
pub struct OutlineInputs<'a> {
    pub toolpath: &'a dyn Fn() -> ToolpathBoundsResult,
    pub edges: &'a dyn Fn() -> Vec<ItemEdge>,
}

fn scan_error(code: OutlineIssueCode, message: impl Into<Reason>) -> OutlineIssue {
    Issue::error(code, message)
}

/// Everything that prevents generating NC: the parameters, within the ranges of the machine's
/// probe (`parameters`), then something to trace: the toolpath bounds, or chosen edges the
/// setup still has.
pub fn plan_outline(
    params: &OutlineParams,
    inputs: OutlineInputs<'_>,
    parameters: &OutlineSpecs,
) -> PlannedOutline {
    let issues = ranged_issues(params, parameters);
    if !issues.is_empty() {
        return Err(issues
            .into_iter()
            .map(|message| scan_error(OutlineIssueCode::InvalidParameters, message))
            .collect());
    }
    let refs = match outline_target(params) {
        OutlineTarget::Toolpath {} => {
            return match (inputs.toolpath)() {
                Ok(bounds) => {
                    Ok(OutlinePlan { params: params.clone(), trace: PlannedTrace::Toolpath { bounds } })
                }
                Err(reason) => Err(vec![scan_error(
                    OutlineIssueCode::NothingToTrace,
                    format!("Nothing to trace: {reason} Trace edges of the stock or fixtures instead."),
                )]),
            };
        }
        OutlineTarget::Edges { edges } => edges,
    };
    if refs.is_empty() {
        return Err(vec![scan_error(
            OutlineIssueCode::NoEdges,
            "Choose edges to trace: Pick edges, or Stock outline.",
        )]);
    }
    let available = (inputs.edges)();
    let found: Vec<ItemEdge> = refs
        .iter()
        .filter_map(|reference| available.iter().find(|edge| edge.r#ref == *reference).cloned())
        .collect();
    let missing = refs.len() - found.len();
    if missing > 0 {
        let one = missing == 1;
        return Err(vec![scan_error(
            OutlineIssueCode::EdgeMissing,
            format!(
                "{} {} of something the setup no longer has on its bed, or that no longer lies flat: remove {}.",
                plural(missing, "chosen edge"),
                if one { "is" } else { "are" },
                if one { "it" } else { "them" }
            ),
        )]);
    }
    Ok(OutlinePlan { params: params.clone(), trace: PlannedTrace::Edges { edges: found } })
}
