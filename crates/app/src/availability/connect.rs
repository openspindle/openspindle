//! Connecting: not while a connection is being made, nor to the device connected or one another
//! app holds; the Connect dialog not while the machine is busy with an operation.

use openspindle_ports::{Availability, ConnectRequest, ConnectionStatus, MachineReason};

use crate::state::AppState;

/// Whether `request` can connect now.
pub(super) fn connect(state: &AppState, request: &ConnectRequest) -> Availability {
    let connection = &state.machine.snapshot.connection;
    if connection.status == ConnectionStatus::Connecting {
        return Availability::unavailable(MachineReason::Connecting);
    }
    let same = |host: &str, port: u16| host == request.host && port == request.port;
    let connected = connection.status == ConnectionStatus::Connected
        && connection.device.as_ref().is_some_and(|device| same(&device.host, device.port));
    if connected {
        return Availability::unavailable(MachineReason::Connected);
    }
    let held = state.machine.devices.iter().any(|device| device.busy && same(&device.host, device.port));
    match held {
        true => Availability::unavailable(MachineReason::OtherApp),
        false => Availability::allowed(),
    }
}

/// Whether the Connect dialog can open now: not while the machine is busy with an operation.
pub(super) fn open_dialog(state: &AppState) -> Availability {
    match &state.machine.snapshot.activity {
        Some(activity) => Availability::unavailable(MachineReason::WaitFor { task: activity.label.clone() }),
        None => Availability::allowed(),
    }
}
