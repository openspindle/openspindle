//! A touch-off's parameters, as stored for any machine, and the ranges a method gives them

use openspindle_machine_contract::Invalid;
use openspindle_reasons::{ParamKey, Reason};
use serde::{Deserialize, Serialize};

use crate::probing::parameters::{
    ParameterSpec, ParameterSpecs, Ranged, is_override_wcs_on, override_wcs_on, spec_issues,
    stored_length_issue,
};
use crate::probing::placement::ProbePlacement;

/// The touch-off parameters that a method gives ranges and defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SingleSurfaceField {
    ProbeTravel,
    Clearance,
}

/// A method's touch-off parameters on a machine (`ProbingMethod::parameters`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleSurfaceSpecs {
    pub probe_travel: ParameterSpec,
    pub clearance: ParameterSpec,
}

/// A machine's touch-off that gives no ranges, as `specs_of` takes it.
impl Default for SingleSurfaceSpecs {
    fn default() -> Self {
        Self {
            probe_travel: ParameterSpec::empty(ParamKey::SingleSurfaceProbeTravel),
            clearance: ParameterSpec::empty(ParamKey::SingleSurfaceClearance),
        }
    }
}

/// The touch-off's numeric parameters' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SingleSurfaceValues {
    pub probe_travel: f64,
    pub clearance: f64,
}

/// Which of the touch-off's numeric parameters a method reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleSurfaceReads {
    pub probe_travel: bool,
    pub clearance: bool,
}

impl ParameterSpecs for SingleSurfaceSpecs {
    type Values = SingleSurfaceValues;
    type Reads = SingleSurfaceReads;

    fn defaults(&self) -> SingleSurfaceValues {
        SingleSurfaceValues { probe_travel: self.probe_travel.default, clearance: self.clearance.default }
    }

    fn reads_all(&self) -> SingleSurfaceReads {
        SingleSurfaceReads { probe_travel: true, clearance: true }
    }
}

/// A touch-off's parameters, as stored for any machine. Its method writes the NC from them at
/// compile time, within the ranges it gives them on the setup's machine (`Ranged`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SingleSurfaceParams {
    /// Longest downward search of the touch, mm.
    pub probe_travel: f64,
    /// Lift above the probed surface once work Z is set, mm.
    pub clearance: f64,
    /// Where the probe touches: below the probe position, or at a stored anchor plus an offset.
    pub placement: ProbePlacement,
    /// Override WCS: whether the surface it touches becomes the machine's work Z0 (the active
    /// work coordinate system, normally G54). Off, it only measures the surface, against the
    /// setup's planned origin. A method that always sets it (`ProbingMethod::forces_work_offset`)
    /// does so whatever this says. Left out, on, as projects before it touched off.
    #[serde(default = "override_wcs_on", skip_serializing_if = "is_override_wcs_on")]
    pub override_wcs: bool,
}

impl SingleSurfaceParams {
    /// Its numeric parameters' values.
    pub fn values(&self) -> SingleSurfaceValues {
        SingleSurfaceValues { probe_travel: self.probe_travel, clearance: self.clearance }
    }

    /// Every reason the stored parameters are invalid, in field order.
    pub fn issues(&self) -> Vec<String> {
        let mut issues: Vec<String> =
            [self.probe_travel, self.clearance].into_iter().filter_map(stored_length_issue).collect();
        issues.extend(self.placement.issues());
        issues
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

impl Ranged for SingleSurfaceParams {
    type Specs = SingleSurfaceSpecs;

    fn ranged_issues(&self, specs: &SingleSurfaceSpecs) -> Vec<Reason> {
        let mut issues = spec_issues(&specs.probe_travel, self.probe_travel);
        issues.extend(spec_issues(&specs.clearance, self.clearance));
        let issues = issues.into_iter().map(Reason::from);
        issues.chain(self.placement.issues().into_iter().map(Reason::from)).collect()
    }
}
