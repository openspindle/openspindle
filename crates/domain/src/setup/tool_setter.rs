//! What a device's tool setter measured, as a setup on that device follows it: the machine Z at
//! which the tool in its spindle met the setter, which places the setup's machine's table in Z
//! (`machine::with_setter`). Followed from each reading of the connected device, once per
//! reading (`toolSetter.sync`), as setups follow its anchors.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::snapshot::ToolSetterReading;

use super::machine::with_setter;
use super::setup::Setup;
use crate::primitives::{check, validate_entity_id};

/// Whether a reading of device `device_id`'s tool setter can be followed: a device id and finite
/// values.
pub fn validate_reading(device_id: &str, reading: &ToolSetterReading) -> Result<(), Invalid> {
    validate_entity_id(device_id)?;
    check(
        [reading.reference_z, reading.current_z, reading.read_at].iter().all(|value| value.is_finite()),
        "Expected finite tool setter values.",
    )
}

/// A setup on device `device_id` with that `reading` of its tool setter (`with_setter`); None
/// for setups on other devices and setups that already have it.
pub fn followed_tool_setter(plate: &Setup, device_id: &str, reading: &ToolSetterReading) -> Option<Setup> {
    let setup = with_setter(&plate.assembly, device_id, reading, &plate.source())?;
    Some(Setup { assembly: setup, ..plate.clone() })
}
