//! Design rules: the project's rule settings (`ruleSettings.set`) and the rules the workspace
//! settings dialog lists.

use serde::{Deserialize, Serialize};

/// How a project reports a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleSeverity {
    Error,
    Warning,
    Ignore,
}

/// How a project sets one rule: its severity and, for a rule with one, its limit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSetting {
    /// The rule's id.
    pub rule: String,
    pub severity: RuleSeverity,
    #[serde(default)]
    pub limit: Option<f64>,
}

/// The rules a project sets otherwise than the rules do by default, in the order they were set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RuleSettings(pub Vec<RuleSetting>);

/// A rule's limit: its default and the range it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleLimit {
    pub default: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub unit: Option<String>,
}

/// A design rule, as the workspace settings dialog lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleOutline {
    pub id: String,
    pub name: String,
    /// What it checks, for the label's tooltip.
    pub description: String,
    /// The stage it runs at ("setup", "program", "run", …).
    pub stage: String,
    /// Whether a project may set it.
    pub configurable: bool,
    /// Its own severity, before the project's settings.
    pub severity: RuleSeverity,
    pub limit: Option<RuleLimit>,
    /// The name of the machine whose own rule it is ("Makera Z1"), which the dialog groups it
    /// under; None for a rule of every machine.
    #[serde(default)]
    pub machine: Option<String>,
}
