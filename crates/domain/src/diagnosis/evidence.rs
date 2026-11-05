//! What diagnosis tests of the connected machine.

use openspindle_machine_contract::switches::SwitchReport;
use openspindle_machine_contract::telemetry::Telemetry;

use crate::machines::definition::MachineDefinition;

/// What is known about the connected machine, as diagnosis tests it: its status, the machine definition it is,
/// and what inspections read of it since it connected.
#[derive(Clone, Copy)]
pub struct MachineEvidence<'a> {
    /// Its status while fresh; None without.
    pub telemetry: Option<&'a Telemetry>,
    /// Why nothing but Stop goes, after a Stop it did not confirm; None otherwise.
    pub lockout: Option<&'a str>,
    /// The machine definition it is; None for a device no machine definition is for.
    pub definition: Option<&'a MachineDefinition>,
    /// Its switches as the last inspection on this connection read them; None before one.
    pub switches: Option<&'a SwitchReport>,
}
