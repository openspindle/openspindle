//! The Connect dialog, and the questions before leaving a running job.

use openspindle_app::{AppState, Command, MachineCmd, availability};
use openspindle_ports::host::SimulatorStatus;
use openspindle_ports::{ConnectRequest, ConnectionStatus, DisconnectRequest, NetworkDevice};

use super::device_card::picture;
use super::{action, cancel, close};
use crate::icon::IconId;
use crate::vm::Availability;
use crate::vm::{ActionVm, ConfirmVm, ConnectSubmit, ConnectVm, DeviceRowVm, EmptyVm, LoadingVm, SubmitVm};

pub(super) fn dialog(state: &AppState) -> ConnectVm {
    let status = &state.machine;
    let connection = &status.snapshot.connection;
    let connecting = connection.status == ConnectionStatus::Connecting;
    let device = connection.device.as_ref().filter(|_| connection.status == ConnectionStatus::Connected);
    let search =
        action(state, "Find Machines", Command::Machine(MachineCmd::Discover)).with_icon(IconId::RefreshCw);
    let searching = (status.devices.is_empty() && search.pending())
        .then(|| LoadingVm::new(search.reason().unwrap_or_default()));
    let empty = (status.devices.is_empty() && !search.pending()).then(|| EmptyVm::new("No machines found"));
    let target = connection.device.as_ref().map(|d| (d.host.as_str(), d.port));
    // The app's own simulator, while it runs.
    let own = match &state.simulator.status {
        SimulatorStatus::Running { port } => Some(*port),
        _ => None,
    };
    let mut found: Vec<&NetworkDevice> = status.devices.iter().collect();
    found.sort_by(|a, b| (&a.name, &a.host, a.port).cmp(&(&b.name, &b.host, b.port)));
    let mut devices: Vec<DeviceRowVm> = found
        .into_iter()
        .map(|found| {
            let here = target == Some((found.host.as_str(), found.port));
            let name = match found.is_simulator() && own == Some(found.port) {
                true => OWN_SIMULATOR.to_owned(),
                false => found.name.clone(),
            };
            let request = ConnectRequest {
                host: found.host.clone(),
                port: found.port,
                name: Some(found.name.clone()),
                confirmed: None,
            };
            let mut action = row_action(state, here && device.is_some(), request);
            if here && connecting {
                action.availability = Availability::pending("Connecting…");
            }
            if found.busy && !here {
                action.availability = Availability::unavailable("In use");
            }
            let place = format!("{}:{}", found.host, found.port);
            DeviceRowVm {
                id: place.clone(),
                name,
                description: place,
                // Connected, the model it reports.
                picture: match (here, device) {
                    (true, Some(device)) => picture(state, Some(&device.model)),
                    _ => None,
                },
                action,
            }
        })
        .collect();
    // A device connected by address, which no search found, leads the list.
    let unlisted = device.filter(|device| {
        let place = format!("{}:{}", device.host, device.port);
        !devices.iter().any(|row| row.id == place)
    });
    if let Some(device) = unlisted {
        let place = format!("{}:{}", device.host, device.port);
        let request =
            ConnectRequest { host: device.host.clone(), port: device.port, name: None, confirmed: None };
        devices.insert(
            0,
            DeviceRowVm {
                id: place.clone(),
                name: device.name.clone(),
                description: place,
                picture: picture(state, Some(&device.model)),
                action: row_action(state, true, request),
            },
        );
    }
    let default_port = state.workspace.outline.definitions.first().and_then(|kit| kit.default_port);
    // Connecting to an address no row lists: the form's button says so.
    let manual = connecting
        && target
            .is_some_and(|(host, port)| !status.devices.iter().any(|d| d.host == host && d.port == port));

    let form_target = ConnectRequest {
        host: String::new(),
        port: default_port.unwrap_or_default(),
        name: None,
        confirmed: None,
    };
    let connect = match manual {
        true => Availability::pending("Connecting…"),
        false => availability(state, &Command::Machine(MachineCmd::Connect(form_target))).into(),
    };
    ConnectVm {
        title: "Connect Machine",
        network_title: "Machines",
        search,
        searching,
        empty,
        devices,
        host_label: "IP Address",
        host_placeholder: "IP Address",
        port_label: "Port",
        port_placeholder: default_port.map_or_else(String::new, |port| port.to_string()),
        connect: SubmitVm::new("Connect", connect, ConnectSubmit { default_port }),
        error: connection.error.clone(),
        close: close(state),
    }
}

/// The name the app's own simulator has in the list.
const OWN_SIMULATOR: &str = "Built-in Simulator";

/// A row's action: Disconnect on the connected device, else Connect to the one `request` names.
fn row_action(state: &AppState, connected: bool, request: ConnectRequest) -> ActionVm {
    match connected {
        true => action(
            state,
            "Disconnect",
            Command::Machine(MachineCmd::Disconnect(DisconnectRequest { confirmed: None })),
        ),
        false => action(state, "Connect", Command::Machine(MachineCmd::Connect(request))),
    }
}

/// Connecting elsewhere while a job runs.
pub(super) fn confirm_connect(state: &AppState, request: &ConnectRequest) -> ConfirmVm {
    let name = request.name.clone().unwrap_or_else(|| request.host.clone());
    ConfirmVm {
        title: format!("Connect to {name}?"),
        body: "The job on the machine keeps running. Stop it first to end it.".to_owned(),
        actions: vec![
            cancel(state),
            action(state, "Connect", Command::Machine(MachineCmd::Connect(request.clone()))),
        ],
        destructive: false,
        outside_closes: true,
    }
}

/// Disconnecting while a job runs.
pub(super) fn confirm_disconnect(state: &AppState, request: DisconnectRequest) -> ConfirmVm {
    let name = state
        .machine
        .snapshot
        .connection
        .device
        .as_ref()
        .map_or_else(|| "the machine".to_owned(), |device| device.name.clone());
    ConfirmVm {
        title: format!("Disconnect from {name}?"),
        body: "The job on the machine keeps running. Stop it first to end it.".to_owned(),
        actions: vec![
            cancel(state),
            action(state, "Disconnect", Command::Machine(MachineCmd::Disconnect(request))),
        ],
        destructive: false,
        outside_closes: true,
    }
}
