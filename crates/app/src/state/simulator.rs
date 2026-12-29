//! The built-in simulator, as its port last said.

use openspindle_ports::Reason;
use openspindle_ports::host::{SimulatorSettings, SimulatorStatus};

#[derive(Clone, Debug, Default)]
pub struct SimulatorView {
    pub settings: Option<SimulatorSettings>,
    pub status: SimulatorStatus,
    /// Why the user's last change was not made.
    pub error: Option<Reason>,
}
