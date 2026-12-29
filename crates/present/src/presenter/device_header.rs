//! The Device page's header, its alerts, and the Reset question.

use openspindle_app::{AppState, Command, DeviceCmd, Dialog, MachineCmd, ShellCmd};
use openspindle_ports::{MachineCommand, MachineState};

use super::{action, cancel, machine, shell, stop_action};
use crate::IconId;
use crate::vm::Availability;
use crate::vm::{ActionVm, AlertVariantVm, AlertVm, ConfirmVm, DeviceHeaderVm};

pub(super) fn vm(state: &AppState) -> DeviceHeaderVm {
    let snapshot = &state.machine.snapshot;
    let connection = &snapshot.connection;
    let device = connection.device.as_ref();
    let alert = |variant: AlertVariantVm, text: &str| AlertVm {
        variant,
        description: Some(text.to_owned()),
        ..AlertVm::default()
    };
    let command_error = state.device.command_error.as_ref().map(|message| {
        let dismiss = action(state, "Dismiss", Command::Device(DeviceCmd::DismissError)).with_icon(IconId::X);
        alert(AlertVariantVm::Destructive, message).with_action(dismiss)
    });
    // The connection's error shows while no command error does.
    let connection_error = match &command_error {
        Some(_) => None,
        None => connection.error.as_deref().map(|error| alert(AlertVariantVm::Destructive, error)),
    };
    let restart_needed = connection.restart_needed.then(|| {
        let reset = action(state, "Reset", Command::Machine(MachineCmd::Reset { confirmed: false }));
        AlertVm {
            icon: Some(IconId::RotateCcw),
            ..alert(AlertVariantVm::Warning, "Saved settings take effect after a restart.")
        }
        .with_action(reset)
    });
    let restarting = connection
        .restarting
        .then(|| alert(AlertVariantVm::Default, "The machine is restarting.").with_pending(true));
    let activity = snapshot
        .activity
        .as_ref()
        .map(|activity| alert(AlertVariantVm::Default, &format!("{}…", activity.label)).with_pending(true));
    let reconnecting = connection
        .reconnecting
        .then(|| alert(AlertVariantVm::Default, "Reconnecting to the machine.").with_pending(true));
    let alerts = [restart_needed, restarting, reconnecting, command_error, connection_error, activity]
        .into_iter()
        .flatten()
        .collect();
    let alarmed = snapshot.telemetry.as_ref().is_some_and(|t| t.state == MachineState::Alarm);
    DeviceHeaderVm {
        picture: device
            .and_then(|device| super::device_card::picture(state, Some(&device.model)))
            .map(crate::vm::MediaVm::Image),
        name: device.map_or_else(|| "Machine".to_owned(), |device| device.name.clone()),
        host: device.map(|device| device.host.clone()),
        connection: connection_action(state).with_icon(IconId::Link2),
        unlock: alarmed
            .then(|| action(state, "Unlock", machine(MachineCommand::Unlock)).with_icon(IconId::LockOpen)),
        reset: action(state, "Reset", Command::Machine(MachineCmd::Reset { confirmed: false }))
            .with_icon(IconId::RotateCcw),
        stop: stop_action(state).with_icon(IconId::Square),
        alerts,
    }
}

/// "Connect…": opens the Connect dialog, which waits only while the machine is busy with an
/// operation, never for the search for devices.
fn connection_action(state: &AppState) -> ActionVm {
    let mut connect = action(state, "Connect…", shell(ShellCmd::OpenDialog(Dialog::Connect)));
    if connect.availability.pending {
        connect.availability = Availability::allowed();
    }
    connect
}

/// "Reset Machine".
pub(super) fn reset_dialog(state: &AppState) -> ConfirmVm {
    ConfirmVm {
        title: "Reset Machine".to_owned(),
        body: "The controller restarts and reconnects.".to_owned(),
        actions: vec![
            cancel(state),
            action(state, "Reset", Command::Machine(MachineCmd::Reset { confirmed: true })),
        ],
        destructive: true,
        outside_closes: true,
    }
}
