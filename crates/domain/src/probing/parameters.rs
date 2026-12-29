//! A probing operation's numeric parameters as its method describes them on a machine: their keys, defaults and ranges, which its form and its validation share.
//!
//! Each task has its own structs (`GridSpecs`, `GridValues`, `GridReads` and the like), tied together
//! by `ParameterSpecs`. `rangedSchema(stored, specs)` is each task's `Ranged::ranged_issues`.

use openspindle_machine_contract::primitives::is_coordinate;
use serde::{Deserialize, Serialize};

use openspindle_reasons::{ParamIssue, ParamIssueKind, ParamKey, Reason};

/// The unit of a parameter: lengths are millimetres and feeds mm/min; counts have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecUnit {
    #[serde(rename = "mm")]
    Millimetres,
    #[serde(rename = "mm/min")]
    MillimetresPerMinute,
}

impl SpecUnit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Millimetres => "mm",
            Self::MillimetresPerMinute => "mm/min",
        }
    }
}

/// The axis a parameter is along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecAxis {
    X,
    Y,
    Z,
}

/// A numeric parameter of a probing operation as its method describes it on a machine: its
/// key, default and the range it takes, which its form and its validation share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParameterSpec {
    pub key: ParamKey,
    /// What the machine's own method does with it, beyond what the parameter is: its editor's
    /// hint says it after its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// Input increment; values need not be multiples of it.
    pub step: f64,
    /// Lengths are millimetres and feeds mm/min; counts have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<SpecUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<SpecAxis>,
    /// Only whole numbers, such as probe point counts; absent is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integer: Option<bool>,
}

impl ParameterSpec {
    /// A parameter a machine gives no range: zeros, as a method it never runs takes them.
    pub fn empty(key: ParamKey) -> Self {
        Self {
            key,
            note: None,
            default: 0.0,
            min: 0.0,
            max: 0.0,
            step: 0.0,
            unit: None,
            axis: None,
            integer: None,
        }
    }
}

/// A parameter per axis, such as a grid's size: X, then Y.
pub type PairSpec = [ParameterSpec; 2];

/// Which of a pair's axes are read: X, then Y.
pub type PairReads = [bool; 2];

/// A method's numeric parameters of a probing operation on a machine, in form order: the values
/// they take (`defaults_of`) and which of them a method reads (`reads_all`).
pub trait ParameterSpecs {
    /// The parameters' values: a number, or a pair per axis.
    type Values;
    /// Which parameters are read: a bool, or a pair per axis.
    type Reads;
    /// The parameters' defaults, as a new operation takes them.
    fn defaults(&self) -> Self::Values;
    /// Every one of the parameters read, a pair in both axes.
    fn reads_all(&self) -> Self::Reads;
}

/// The parameters' defaults, as a new operation takes them.
pub fn defaults_of<S: ParameterSpecs>(specs: &S) -> S::Values {
    specs.defaults()
}

/// Every one of the parameters read, a pair in both axes.
pub fn reads_all<S: ParameterSpecs>(specs: &S) -> S::Reads {
    specs.reads_all()
}

/// A pair's defaults.
pub fn pair_defaults(spec: &PairSpec) -> [f64; 2] {
    [spec[0].default, spec[1].default]
}

/// A count's default, as a whole number (integer specs default to one).
pub fn count_default(spec: &ParameterSpec) -> i64 {
    spec.default.round() as i64
}

/// What is wrong with a value of its parameter; empty within its range. A value that is no
/// finite number is required (or not a whole number), as zod reports a number schema's type
/// failure; a fractional value of an integer spec is not a whole number, and its range is checked
/// too.
pub fn spec_issues(spec: &ParameterSpec, value: f64) -> Vec<ParamIssue> {
    let issue = |kind| ParamIssue { key: spec.key.clone(), kind };
    let integer = spec.integer == Some(true);
    if !value.is_finite() {
        return vec![issue(if integer { ParamIssueKind::NotWhole } else { ParamIssueKind::Required })];
    }
    let mut issues = vec![];
    // zod's int is a safe integer.
    if integer && (value.fract() != 0.0 || value.abs() > 9_007_199_254_740_991.0) {
        issues.push(issue(ParamIssueKind::NotWhole));
    }
    if value < spec.min || value > spec.max {
        let unit = spec.unit.map(|unit| unit.as_str().to_owned());
        issues.push(issue(ParamIssueKind::OutOfRange { min: Some(spec.min), max: Some(spec.max), unit }));
    }
    issues
}

/// What is wrong with a pair's values: X's, then Y's.
pub fn pair_issues(spec: &PairSpec, values: [f64; 2]) -> Vec<ParamIssue> {
    let mut issues = spec_issues(&spec[0], values[0]);
    issues.extend(spec_issues(&spec[1], values[1]));
    issues
}

/// An operation's stored parameters within the ranges its method gives them on a machine, as
/// its form and its NC take them: the stored checks, each of
/// the specs' fields held to its range instead.
pub trait Ranged {
    type Specs;
    /// Every reason the parameters do not parse within the ranges, in field order; empty where
    /// they do.
    fn ranged_issues(&self, specs: &Self::Specs) -> Vec<Reason>;
}

/// Every reason parameters do not parse within their method's ranges (`Ranged`).
pub fn ranged_issues<P: Ranged>(params: &P, specs: &P::Specs) -> Vec<Reason> {
    params.ranged_issues(specs)
}

/// A stored length: positive and within the coordinate limit. The message stands in for zod's
/// own.
pub(crate) fn stored_length_issue(value: f64) -> Option<String> {
    (!(value > 0.0 && is_coordinate(value)))
        .then(|| "Expected a positive length within ±10000 mm.".to_owned())
}

/// Override WCS as projects before it stored it: on, the probing writes the machine's work offset.
pub(crate) const fn override_wcs_on() -> bool {
    true
}

/// Whether Override WCS is on, which projects store by leaving it out.
pub(crate) fn is_override_wcs_on(value: &bool) -> bool {
    *value
}
