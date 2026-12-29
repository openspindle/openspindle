//! A height grid's parameters, as stored for any machine, and the ranges a method gives them

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::COORDINATE_LIMIT;
use openspindle_reasons::Reason;
use serde::{Deserialize, Serialize};

use crate::probing::parameters::{
    PairReads, PairSpec, ParameterSpec, ParameterSpecs, Ranged, count_default, pair_defaults, pair_issues,
    spec_issues, stored_length_issue,
};
use crate::probing::placement::ProbePlacement;

/// The grid's numeric parameters, in form order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GridField {
    Size,
    Points,
    Clearance,
}

/// A method's grid parameters on a machine (`ProbingMethod::parameters`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridSpecs {
    pub size: PairSpec,
    pub points: PairSpec,
    pub clearance: ParameterSpec,
}

/// The grid's numeric parameters' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridValues {
    pub size: [f64; 2],
    pub points: [i64; 2],
    pub clearance: f64,
}

/// Which of the grid's numeric parameters a method reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridReads {
    pub size: PairReads,
    pub points: PairReads,
    pub clearance: bool,
}

impl ParameterSpecs for GridSpecs {
    type Values = GridValues;
    type Reads = GridReads;

    fn defaults(&self) -> GridValues {
        GridValues {
            size: pair_defaults(&self.size),
            points: [count_default(&self.points[0]), count_default(&self.points[1])],
            clearance: self.clearance.default,
        }
    }

    fn reads_all(&self) -> GridReads {
        GridReads { size: [true, true], points: [true, true], clearance: true }
    }
}

/// A height grid's parameters, as stored for any machine. Its method writes the NC from them at
/// compile time, within the ranges it gives them on the setup's machine (`Ranged`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridParams {
    /// Grid extent from its start along X and along Y, mm.
    pub size: [f64; 2],
    /// Endpoint-inclusive probe points along X and along Y.
    pub points: [i64; 2],
    /// Lift above the detected surface between samples, mm.
    pub clearance: f64,
    pub placement: ProbePlacement,
    /// Pause after probing so the measured height map can be reviewed before continuing.
    pub review_after_probe: bool,
}

/// A stored count: 2 or more, within the coordinate limit. The message stands in for zod's own.
fn stored_count_issue(value: i64) -> Option<String> {
    (!(2..=COORDINATE_LIMIT as i64).contains(&value))
        .then(|| "Expected at least 2 points, at most 10000.".to_owned())
}

impl GridParams {
    /// Every reason the stored parameters are invalid, in field order.
    pub fn issues(&self) -> Vec<String> {
        let mut issues: Vec<String> =
            self.size.iter().filter_map(|value| stored_length_issue(*value)).collect();
        issues.extend(self.points.iter().filter_map(|value| stored_count_issue(*value)));
        issues.extend(stored_length_issue(self.clearance));
        issues.extend(self.placement.issues());
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

impl Ranged for GridParams {
    type Specs = GridSpecs;

    fn ranged_issues(&self, specs: &GridSpecs) -> Vec<Reason> {
        let mut issues = pair_issues(&specs.size, self.size);
        issues.extend(pair_issues(&specs.points, [self.points[0] as f64, self.points[1] as f64]));
        issues.extend(spec_issues(&specs.clearance, self.clearance));
        let issues = issues.into_iter().map(Reason::from);
        issues.chain(self.placement.issues().into_iter().map(Reason::from)).collect()
    }
}
