//! The built-in simulator (P14): the Device Simulator card and Settings' switch.

use openspindle_app::{AppState, Command, DeviceCmd};
use openspindle_ports::MachineReason;
use openspindle_ports::host::{SimulatorPatch, SimulatorStatus};

use super::{action, card_header};
use crate::vm::{SelectFieldVm, SimulatorSettingsVm, SimulatorVm, ToggleVm};

/// The speeds the simulator moves at: how many times faster than the machine (host's
/// SIMULATOR_SPEEDS).
const SPEEDS: [u8; 5] = [1, 2, 5, 10, 20];

const SPEED_HINT: &str = "How many times faster than the machine the simulator moves.";

pub(super) fn vm(state: &AppState) -> SimulatorVm {
    let device = state.machine.snapshot.connection.device.as_ref();
    // The app's own simulator, while it runs, is the connected device.
    let visible = match (device, &state.simulator.status) {
        (Some(device), SimulatorStatus::Running { port }) => device.is_simulator() && device.port == *port,
        _ => false,
    };
    if !visible {
        return SimulatorVm::default();
    }
    let current = state.simulator.settings.map(|settings| settings.speed);
    let speed = |speed: u8| {
        let action = action(state, format!("{speed}×"), Command::Device(DeviceCmd::SimulatorSpeed(speed)));
        (current == Some(speed), action)
    };
    SimulatorVm {
        visible,
        header: card_header("Simulator"),
        speed: SelectFieldVm::marked("Speed", SPEEDS.into_iter().map(speed).collect()).with_hint(SPEED_HINT),
        error: state.simulator.error.as_ref().map(super::reason_words::reason_text),
    }
}

pub(super) fn settings(state: &AppState) -> SimulatorSettingsVm {
    // The simulator the machine definitions bring, by its name.
    let kits = &state.workspace.outline.definitions;
    let (Some(settings), Some(label)) =
        (state.simulator.settings, kits.iter().find_map(|kit| kit.simulator.as_deref()))
    else {
        return SimulatorSettingsVm::default();
    };
    let flip = SimulatorPatch { enabled: Some(!settings.enabled), ..SimulatorPatch::default() };
    let error = state.simulator.error.as_ref().map(super::reason_words::reason_text).or_else(|| match &state
        .simulator
        .status
    {
        SimulatorStatus::Failed { message } => Some(super::reason_words::reason_text(
            &MachineReason::SimulatorNotRunning { message: message.clone() }.into(),
        )),
        _ => None,
    });
    SimulatorSettingsVm {
        switch: Some(ToggleVm {
            hint: None,
            label: label.into(),
            on: Some(settings.enabled),
            action: action(state, label, Command::Device(DeviceCmd::Simulator(flip))),
        }),
        error,
    }
}
