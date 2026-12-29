//! An outline's parameters, as stored for any machine, and the ranges a method gives them

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::primitives::is_coordinate;
use openspindle_reasons::{ParamKey, Reason};
use serde::{Deserialize, Serialize};

use crate::models::composition::GeometryRef;
use crate::probing::parameters::{ParameterSpec, ParameterSpecs, Ranged, spec_issues};
use crate::setup::item_edges::validate_edge;

/// The trace's numeric parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutlineField {
    TravelZ,
    Feed,
}

/// A method's trace parameters on a machine (`ProbingMethod::parameters`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineSpecs {
    pub travel_z: ParameterSpec,
    pub feed: ParameterSpec,
}

/// A machine's trace that gives no ranges, as `specs_of` takes it.
impl Default for OutlineSpecs {
    fn default() -> Self {
        Self {
            travel_z: ParameterSpec::empty(ParamKey::OutlineTravelZ),
            feed: ParameterSpec::empty(ParamKey::OutlineFeed),
        }
    }
}

/// The trace's numeric parameters' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlineValues {
    pub travel_z: f64,
    pub feed: f64,
}

/// Which of the trace's numeric parameters a method reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineReads {
    pub travel_z: bool,
    pub feed: bool,
}

impl ParameterSpecs for OutlineSpecs {
    type Values = OutlineValues;
    type Reads = OutlineReads;

    fn defaults(&self) -> OutlineValues {
        OutlineValues { travel_z: self.travel_z.default, feed: self.feed.default }
    }

    fn reads_all(&self) -> OutlineReads {
        OutlineReads { travel_z: true, feed: true }
    }
}

/// A sanity bound for stored feeds, mm/min; the method sets the usable range.
const STORED_FEED_LIMIT: f64 = 100_000.0;

/// The most edges one outline traces.
pub const OUTLINE_EDGE_LIMIT: usize = 32;

/// What an outline traces: the setup's toolpath bounds, in work coordinates, or edges of its
/// stock and fixtures (`GeometryRef` of an `Entity::Edge`), where its setup puts them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum OutlineTarget {
    Toolpath {},
    Edges { edges: Vec<GeometryRef> },
}

impl OutlineTarget {
    /// Every reason the target is invalid.
    pub fn issues(&self) -> Vec<String> {
        let Self::Edges { edges } = self else { return vec![] };
        let mut issues = vec![];
        if edges.len() > OUTLINE_EDGE_LIMIT {
            // Stands in for zod's own message.
            issues.push(format!("Choose at most {OUTLINE_EDGE_LIMIT} edges."));
        }
        issues.extend(edges.iter().filter_map(|edge| validate_edge(edge).err().map(|invalid| invalid.0)));
        issues
    }
}

/// An outline's parameters, as stored for any machine. Its method traces its target at compile
/// time, within the ranges it gives them on the setup's machine (`Ranged`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutlineParams {
    /// Machine Z of the trace (G53), mm.
    pub travel_z: f64,
    /// Feed of the traced edges, mm/min.
    pub feed: f64,
    /// Pause after the trace so the outline can be checked before the job goes on.
    pub pause_after_scan: bool,
    /// What it traces; absent, the toolpath bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<OutlineTarget>,
}

impl OutlineParams {
    /// Every reason the stored parameters are invalid, in field order. The messages stand in
    /// for zod's own.
    pub fn issues(&self) -> Vec<String> {
        let mut issues = vec![];
        if !is_coordinate(self.travel_z) {
            issues.push("Use a machine Z within ±10000 mm.".to_owned());
        }
        if !(self.feed > 0.0 && self.feed <= STORED_FEED_LIMIT) {
            issues.push("Use a feed above 0, at most 100000 mm/min.".to_owned());
        }
        issues.extend(self.target.iter().flat_map(OutlineTarget::issues));
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

impl Ranged for OutlineParams {
    type Specs = OutlineSpecs;

    fn ranged_issues(&self, specs: &OutlineSpecs) -> Vec<Reason> {
        let mut issues = spec_issues(&specs.travel_z, self.travel_z);
        issues.extend(spec_issues(&specs.feed, self.feed));
        let issues = issues.into_iter().map(Reason::from);
        issues.chain(self.target.iter().flat_map(OutlineTarget::issues).map(Reason::from)).collect()
    }
}

/// What an outline traces, the toolpath bounds where it does not say.
pub fn outline_target(params: &OutlineParams) -> OutlineTarget {
    params.target.clone().unwrap_or(OutlineTarget::Toolpath {})
}

/// Whether an outline traces edges rather than the toolpath bounds (`outline_target`), without
/// copying them.
pub fn traces_edges(params: &OutlineParams) -> bool {
    matches!(params.target, Some(OutlineTarget::Edges { .. }))
}
