//! The Job view's overlay (P26): the machine's status, from its telemetry, over the 3D view.

use openspindle_app::AppState;

use crate::format::number_text;
use crate::icon::IconId;
use crate::vm::{JobOverlaysVm, MachineStatusVm, ReadingLead, ReadingVm};

pub(super) fn vm(state: &AppState) -> JobOverlaysVm {
    let Some(telemetry) = state.machine.snapshot.telemetry.as_ref() else {
        return JobOverlaysVm::default();
    };
    let status = MachineStatusVm {
        temperature: status_row(
            IconId::Thermometer,
            number_text(telemetry.spindle_temperature, 1),
            "Spindle Temperature, °C",
        ),
        speed: status_row(IconId::RotateCw, number_text(telemetry.spindle_rpm, 0), "Spindle Speed, rpm"),
        vacuum: status_row(
            IconId::Fan,
            output_text(telemetry.vacuum_on, telemetry.vacuum_power),
            "Vacuum Power, %",
        ),
        air: status_row(
            IconId::Wind,
            output_text(telemetry.spindle_air_on, telemetry.spindle_air_power),
            "Spindle Air Power, %",
        ),
        feed: status_row(IconId::Gauge, number_text(telemetry.feed, 0), "Feed Rate, mm/min"),
    };
    JobOverlaysVm { status: Some(status) }
}

/// A status row: its icon, its value, and what it reads as the row's tooltip.
pub(super) fn status_row(icon: IconId, value: String, hint: &str) -> ReadingVm {
    ReadingVm::new("", value, "").with_lead(ReadingLead::Icon(icon)).with_hint(hint)
}

/// An output's power while it is on, Off while it is off, a dash while unknown.
fn output_text(on: Option<bool>, power: Option<f64>) -> String {
    match (on, power) {
        (None, _) => String::new(),
        (Some(false), _) => "Off".to_owned(),
        (Some(true), None) => "On".to_owned(),
        (Some(true), power) => number_text(power, 0),
    }
}
