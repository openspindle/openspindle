//! The Device Overrides card (P07).

use openspindle_app::{AppState, availability};
use openspindle_ports::MachineCommand;

use super::{card_header, machine};
use crate::format::number_text;
use crate::vm::{NumberFieldVm, OverrideApply, OverrideKind, OverrideVm, OverridesVm, SubmitVm};

pub(super) fn vm(state: &AppState) -> OverridesVm {
    let snapshot = &state.machine.snapshot;
    let telemetry = snapshot.telemetry.as_ref();
    let range = snapshot.limits.map(|l| (l.override_min, l.override_max));
    let row = |kind: OverrideKind, reported: Option<f64>| {
        let (key, label, apply, command) = match kind {
            OverrideKind::Feed => (
                "feed",
                "Feed Override",
                "Apply Feed Override",
                MachineCommand::FeedOverride { percent: 100.0 },
            ),
            OverrideKind::Spindle => (
                "spindle",
                "Spindle Override",
                "Apply Spindle Override",
                MachineCommand::SpindleOverride { percent: 100.0 },
            ),
        };
        let availability = availability(state, &machine(command));
        OverrideVm {
            field: NumberFieldVm::typed(label, None)
                .with_key(key)
                .with_unit(Some("%"))
                .with_placeholder(reported.map(|percent| number_text(Some(percent), 0)).unwrap_or_default())
                .with_range(range)
                .whole(true)
                .optional(true)
                .with_availability(availability.clone().into()),
            apply: SubmitVm::new("Apply", availability.into(), OverrideApply::new(kind)).with_tooltip(apply),
        }
    };
    OverridesVm {
        header: card_header("Overrides"),
        feed: row(OverrideKind::Feed, telemetry.and_then(|t| t.feed_override)),
        spindle: row(OverrideKind::Spindle, telemetry.and_then(|t| t.spindle_override)),
    }
}
