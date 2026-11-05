//! AI agents: the control channel agents reach the app on, and installing OpenSpindle in the AI
//! apps they run in (`AgentsPort`). An agent's commands run as its own, and its machine commands
//! wait for the user's approval; nothing here moves the machine.

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::{HostError, InstallState};
use crate::BoxFuture;

/// An AI app OpenSpindle can be installed in, as an MCP server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentApp {
    ClaudeDesktop,
    ClaudeCode,
}

impl AgentApp {
    pub const ALL: [AgentApp; 2] = [AgentApp::ClaudeDesktop, AgentApp::ClaudeCode];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "Claude Desktop",
            Self::ClaudeCode => "Claude Code",
        }
    }
}

/// OpenSpindle in one app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInstall {
    pub app: AgentApp,
    pub state: InstallState,
    /// What Install writes or runs: the config file's full path, or the exact command line.
    pub target: String,
    /// Why it is NotFound, in words ("openspindle-mcp is not beside the app.").
    pub reason: Option<String>,
}

/// The control channel and the installs, latest wins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsStatus {
    /// The control channel's loopback port while it listens.
    pub listening: Option<u16>,
    /// `--control` keeps it on for this run, whatever the setting says.
    pub developer_override: bool,
    pub error: Option<String>,
    /// The connected clients' names.
    pub clients: Vec<String>,
    pub installs: Vec<AgentInstall>,
}

pub trait AgentsPort: Send + Sync {
    fn status(&self) -> watch::Receiver<AgentsStatus>;
    /// Looks again for the apps and what is installed in them (when the Agents dialog opens).
    fn refresh(&self) -> BoxFuture<'_, Result<(), HostError>>;
    /// Writes or runs what `AgentInstall.target` says. Never retried.
    fn install(&self, app: AgentApp) -> BoxFuture<'_, Result<(), HostError>>;
}
