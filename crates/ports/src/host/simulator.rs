//! The built-in simulator's settings and status.

use serde::{Deserialize, Serialize};

/// Whether the simulator runs, where it listens, and how fast it moves. The port defaults to
/// 2223 (the adapter's); tests set a free port of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulatorSettings {
    pub enabled: bool,
    pub port: u16,
    /// How many times faster than the machine it moves.
    pub speed: u8,
}

/// The settings a change sets; the others stay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SimulatorPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<u8>,
}

/// Whether the simulator runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SimulatorStatus {
    #[default]
    Stopped,
    Starting,
    Running {
        port: u16,
    },
    /// It did not start or stopped by itself (no Node.js, the port in use), in words for the
    /// user.
    Failed {
        message: String,
    },
}
