//! The Device Spindle card (P07).

use openspindle_app::{AppState, availability};
use openspindle_ports::MachineCommand;

use super::{action, card_header, machine, reading};
use crate::format::number_text;
use crate::icon::IconId;
use crate::vm::{NumberFieldVm, SpindleStart, SpindleVm, SubmitVm};

pub(super) fn vm(state: &AppState) -> SpindleVm {
    let snapshot = &state.machine.snapshot;
    let telemetry = snapshot.telemetry.as_ref();
    let start = availability(state, &machine(MachineCommand::SpindleStart { rpm: 0.0 }));
    let actual = telemetry.and_then(|t| t.spindle_rpm).map(|rpm| number_text(Some(rpm), 0));
    SpindleVm {
        header: card_header("Spindle"),
        target: NumberFieldVm::typed("Target Speed", None)
            .with_placeholder("Target Speed")
            .with_unit(Some("rpm"))
            .with_range(snapshot.limits.map(|l| (l.spindle_rpm_min, l.spindle_rpm_max)))
            .whole(true)
            .optional(true)
            .with_availability(start.clone().into()),
        start: SubmitVm::new("Set Speed", start.into(), SpindleStart)
            .with_icon(IconId::Play)
            .with_tooltip("Set Spindle Speed"),
        stop: action(state, "Stop", machine(MachineCommand::SpindleStop)).with_icon(IconId::Square),
        actual: reading("Actual Speed", actual.unwrap_or_default(), "rpm"),
    }
}
