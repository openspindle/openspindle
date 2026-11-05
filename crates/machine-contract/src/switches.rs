//! The machine's switches as one read found them.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwitchAxis {
    X,
    Y,
    Z,
    A,
    B,
    C,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SwitchEnd {
    Min,
    Max,
}

/// One of the machine's home switches as it reads: the axis it homes, the end it sits at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeSwitch {
    pub axis: SwitchAxis,
    pub end: SwitchEnd,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwitchReport {
    /// At most 6.
    pub homes: Vec<HomeSwitch>,
    /// Whether the probe input reads triggered; None where the machine does not say.
    pub probe: Option<bool>,
    /// When it was read, in milliseconds since the epoch.
    pub at: f64,
}
