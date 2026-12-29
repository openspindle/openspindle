//! The machine's configuration: read as the machine allows, not while a save runs; saved only
//! after a read on this connection, and not after a failed save of the same field until it is
//! read again.

use openspindle_ports::{
    Availability, AvailabilityKey, ConfigurationChange, MachineReason, WriteConfigurationRequest,
};

use crate::state::{AppState, ConfigurationTarget};

const CONNECTION_CHANGED: MachineReason = MachineReason::ConnectionChanged;

/// What a change writes: the whole text, or one key.
pub fn target_of(change: &ConfigurationChange) -> ConfigurationTarget {
    let key = |name: &str| ConfigurationTarget::Key(name.to_owned());
    match change {
        ConfigurationChange::Content { .. } => ConfigurationTarget::Text,
        ConfigurationChange::VacuumDefaultPower { .. } => key(ConfigurationTarget::VACUUM_DEFAULT_POWER),
        ConfigurationChange::CameraPicture { .. } => key(ConfigurationTarget::CAMERA_PICTURE),
    }
}

/// Whether the configuration can be read now: pending while it is read, else the snapshot's
/// entry, then not while a save runs.
pub(super) fn read(state: &AppState) -> Availability {
    if state.configuration.reading(&state.tasks) {
        return Availability::pending(MachineReason::ReadingConfiguration);
    }
    let machine = state.machine.snapshot.availability_of(AvailabilityKey::ReadConfiguration);
    match machine.allowed && state.configuration.writing(&state.tasks) {
        true => Availability::unavailable(MachineReason::WaitConfigurationSaved),
        false => machine,
    }
}

/// Whether a change of `target` can be saved now: as the machine allows a save, to the
/// configuration read on this connection, and not after its last save failed until it is read
/// again.
pub fn writable(state: &AppState, target: &ConfigurationTarget) -> Availability {
    let snapshot = &state.machine.snapshot;
    let machine =
        super::after_in_flight(state, snapshot.availability_of(AvailabilityKey::WriteConfiguration));
    if !machine.allowed {
        return machine;
    }
    let view = &state.configuration;
    let Some(configuration) = &view.configuration else {
        return Availability::unavailable(MachineReason::ReadConfigurationFirst);
    };
    if snapshot.connection.id.as_deref() != Some(configuration.connection_id.as_str()) {
        return Availability::unavailable(CONNECTION_CHANGED);
    }
    match &view.last_write {
        Some((written, Err(_))) if written == target => {
            Availability::unavailable(MachineReason::ReloadConfigurationFirst)
        }
        _ => Availability::allowed(),
    }
}

/// Whether `request` can be saved now: as its field is writable, made for this connection.
pub(super) fn write(state: &AppState, request: &WriteConfigurationRequest) -> Availability {
    let writable = writable(state, &target_of(&request.change));
    if !writable.allowed {
        return writable;
    }
    let connection = state.machine.snapshot.connection.id.as_deref();
    match connection == Some(request.connection_id.as_str()) {
        true => Availability::allowed(),
        false => Availability::unavailable(CONNECTION_CHANGED),
    }
}
