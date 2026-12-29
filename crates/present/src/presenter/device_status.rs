//! The Device Status card (P07).

use openspindle_app::AppState;
use openspindle_ports::ConnectionStatus;

use super::{reading, state_label};
use crate::format::number_text;
use crate::vm::{DeviceStatusVm, LoadingVm, ReadingVm};

const TOOL_LENGTH_OFFSET_HINT: &str = "Measured against the tool that set work Z.";

pub(super) fn vm(state: &AppState) -> DeviceStatusVm {
    let snapshot = &state.machine.snapshot;
    let connection = &snapshot.connection;
    let telemetry = snapshot.telemetry.as_ref();
    let connected = connection.status == ConnectionStatus::Connected;
    let machine_state = match (connection.restarting, telemetry) {
        (true, _) => Some("Restarting"),
        (false, Some(telemetry)) if connected => Some(state_label(telemetry.state)),
        (false, _) => None,
    };
    // Only what the machine reports: nothing stands in for the rest.
    let known = |label: &'static str, value: Option<f64>, decimals: usize, unit: &'static str| {
        value.map(|value| reading(label, number_text(Some(value), decimals), unit))
    };
    let readings: Vec<ReadingVm> = [
        machine_state.map(|name| reading("State", name.to_owned(), "")),
        known("Feed Rate", telemetry.and_then(|t| t.feed), 0, "mm/min"),
        known("Tool Length Offset", telemetry.and_then(|t| t.tool_offset), 3, "mm")
            .map(|row| row.with_hint(TOOL_LENGTH_OFFSET_HINT)),
        known("Spindle Temperature", telemetry.and_then(|t| t.spindle_temperature), 0, "°C"),
        known("Controller Temperature", telemetry.and_then(|t| t.controller_temperature), 0, "°C"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let waiting = connected && telemetry.is_none() && !connection.restarting;
    DeviceStatusVm { readings, loading: waiting.then(|| LoadingVm::new("Reading status…")) }
}
