//! The machine definitions OpenSpindle knows, and the machine definition of a setup, a device or a machine by its name

use std::sync::LazyLock;

use super::definition::MachineDefinition;
use super::makera_z1::definition::MAKERA_Z1;
use crate::models::composition::{Assembly, Model, ModelSource, OccurrenceSource};
use crate::models::naming::model_key;
use crate::setup::setup::Setup;

/// Why what needs a setup's machine's machine definition refuses a setup on a machine no machine definition has.
pub const NO_DEFINITION: &str = "OpenSpindle doesn't know the setup's machine.";

/// The machine definitions of the machines OpenSpindle knows.
pub static MACHINE_DEFINITIONS: LazyLock<Vec<&'static MachineDefinition>> =
    LazyLock::new(|| vec![&*MAKERA_Z1]);

/// The machine a new project is set up on, its bare bed, until it has a device; and the
/// workspace profile's, which no device has.
pub static STARTER: LazyLock<&'static MachineDefinition> = LazyLock::new(|| &*MAKERA_Z1);

/// The machine definition whose machine model is named `name` (`model_key`), as Fusion names the machine a
/// setup is on ("Makera Z1 3 axis"); None for a machine no machine definition has.
pub fn definition_of_machine(name: &str) -> Option<&'static MachineDefinition> {
    let key = model_key(name);
    MACHINE_DEFINITIONS.iter().copied().find(|kit| model_key(&kit.machine.name) == key)
}

/// The machine definition whose machine is the model `id`; None for a model no machine definition has.
pub fn definition_of_model(id: &str) -> Option<&'static MachineDefinition> {
    MACHINE_DEFINITIONS.iter().copied().find(|kit| kit.machine.id == id)
}

/// The machine definition of id `id` (`MachineDefinition::id`); None for an id no machine definition has.
pub fn definition_by_id(id: &str) -> Option<&'static MachineDefinition> {
    MACHINE_DEFINITIONS.iter().copied().find(|kit| kit.id == id)
}

/// The machine definition whose machine `model` is: its own, or the one a copy of it names (`Model::definition`); None
/// for a model no machine definition has.
pub fn definition_of_machine_model(model: &Model) -> Option<&'static MachineDefinition> {
    definition_of_model(&model.id).or_else(|| definition_by_id(model.definition.as_deref()?))
}

/// The machine definition made for a device model; None when there is none.
pub fn definition_for_device(device_model: &str) -> Option<&'static MachineDefinition> {
    MACHINE_DEFINITIONS.iter().copied().find(|kit| kit.is_for(device_model))
}

/// The machine definition of a device by its id (`ConnectedDevice::machine_id`: its model, a colon and its
/// name); None for an id of another form, or a device whose model has none.
pub fn definition_for_device_id(device_id: &str) -> Option<&'static MachineDefinition> {
    let (model, _) = device_id.split_once(':')?;
    definition_for_device(model)
}

/// The machine definition of the machine a setup is on: its machine occurrence's model's (`definition_of_machine_model`), that
/// model found among `models`; None for a machine no machine definition has.
pub fn definition_of_assembly(
    setup: &Assembly,
    models: &dyn ModelSource,
) -> Option<&'static MachineDefinition> {
    match &setup.machine.model {
        OccurrenceSource::Model { id } => {
            definition_of_model(id).or_else(|| definition_of_machine_model(models.model(id)?))
        }
        OccurrenceSource::FixedBox { .. }
        | OccurrenceSource::RelativeBox { .. }
        | OccurrenceSource::CoordinateSystem => None,
    }
}

/// The machine definition of the machine a setup is set up on (`definition_of_assembly`).
pub fn definition_for_setup(plate: &Setup) -> Option<&'static MachineDefinition> {
    definition_of_assembly(&plate.assembly, &plate.source())
}
