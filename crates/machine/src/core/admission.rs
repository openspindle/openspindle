//! What the machine's rules decide about a request, and the availability
//! every control shows, from the same rules.

use std::collections::BTreeMap;

use openspindle_machine_contract::command_rules::{
    Admission, AdmissionContext, AdmissionRequest, CommandSubject, Operation, command_rules,
};
use openspindle_machine_contract::commands::{ControlLimits, GoToTarget, MachineCommand};
use openspindle_machine_contract::snapshot::{Availability, AvailabilityKey};
use openspindle_machine_contract::telemetry::{Axis, Telemetry};
use openspindle_rules::{ReportedSeverity, RuleRun, run_rules};

/// It goes when it breaks none of the machine's rules, and otherwise the first it breaks
/// decides, refusing it as an error or deferring it as a warning, for its problem.
pub fn admit(request: AdmissionRequest<'_>, context: &AdmissionContext<'_>) -> Admission {
    let rules = command_rules();
    let subject = CommandSubject { request, context };
    let failures = run_rules(&rules, [&subject], &RuleRun::default());
    let Some(failure) = failures.first() else { return Admission::Allow };
    let reason = failure.explain().problem;
    match failure.failure.severity {
        ReportedSeverity::Error => Admission::Refuse(reason),
        ReportedSeverity::Warning => Admission::Defer(reason),
    }
}

/// Availability's connection id: execute checks the actual one.
const ANY_CONNECTION: &str = "00000000-0000-4000-8000-000000000000";

/// The representative command behind a command's availability entry (toggles flip the reported
/// state), within the machine's control limits, so availability tells its state; None for the
/// machine's other requests.
fn representative(
    key: AvailabilityKey,
    telemetry: Option<&Telemetry>,
    limits: &ControlLimits,
) -> Option<MachineCommand> {
    let not_on = |on: Option<bool>| on != Some(true);
    let command = match key {
        AvailabilityKey::Jog => MachineCommand::Jog {
            axis: Axis::X,
            distance: 1f64.clamp(limits.jog_min_distance, limits.jog_max_distance),
            speed_scale: 0.1f64.clamp(limits.jog_min_speed_scale, limits.jog_max_speed_scale),
        },
        AvailabilityKey::Zero => MachineCommand::Zero { axes: vec![Axis::X] },
        AvailabilityKey::TouchOff => MachineCommand::TouchOff { axis: Axis::X, position: 0.0 },
        AvailabilityKey::SetWorkOffset => MachineCommand::SetWorkOffset { x: 0.0, y: 0.0, z: None },
        AvailabilityKey::GoTo => MachineCommand::GoTo { target: GoToTarget::Clearance },
        // The middle of the machine's travel.
        AvailabilityKey::MoveTo => {
            let middle = |index: usize| {
                limits.travel.map_or(0.0, |travel| (travel.min[index] + travel.max[index]) / 2.0)
            };
            MachineCommand::MoveTo { x: middle(0), y: middle(1), z: None, approach: None }
        }
        // A short touch down from the middle of the machine's travel.
        AvailabilityKey::ProbeTouch => {
            let middle = |index: usize| {
                limits.travel.map_or(0.0, |travel| (travel.min[index] + travel.max[index]) / 2.0)
            };
            let from = [middle(0), middle(1), middle(2)];
            MachineCommand::ProbeTouch { from, to: [from[0], from[1], from[2] - 1.0], feed: 100.0 }
        }
        AvailabilityKey::SpindleStart => {
            let target =
                telemetry.and_then(|telemetry| telemetry.spindle_target_rpm).filter(|rpm| *rpm != 0.0);
            MachineCommand::SpindleStart {
                rpm: target
                    .unwrap_or(limits.spindle_rpm_max)
                    .clamp(limits.spindle_rpm_min, limits.spindle_rpm_max),
            }
        }
        AvailabilityKey::Light => {
            MachineCommand::Light { enabled: not_on(telemetry.and_then(|t| t.light_on)) }
        }
        AvailabilityKey::LightOffWhenIdle => {
            MachineCommand::LightOffWhenIdle { connection_id: ANY_CONNECTION.into() }
        }
        AvailabilityKey::Beep => MachineCommand::Beep { enabled: not_on(telemetry.and_then(|t| t.beep_on)) },
        AvailabilityKey::Vacuum => {
            MachineCommand::Vacuum { enabled: not_on(telemetry.and_then(|t| t.vacuum_on)) }
        }
        AvailabilityKey::VacuumAuto => {
            MachineCommand::VacuumAuto { enabled: not_on(telemetry.and_then(|t| t.vacuum_auto)) }
        }
        AvailabilityKey::FeedOverride => {
            MachineCommand::FeedOverride { percent: 100f64.clamp(limits.override_min, limits.override_max) }
        }
        AvailabilityKey::SpindleOverride => MachineCommand::SpindleOverride {
            percent: 100f64.clamp(limits.override_min, limits.override_max),
        },
        AvailabilityKey::Home => MachineCommand::Home,
        AvailabilityKey::Unlock => MachineCommand::Unlock,
        AvailabilityKey::SpindleStop => MachineCommand::SpindleStop,
        AvailabilityKey::Pause => MachineCommand::Pause,
        AvailabilityKey::Resume => MachineCommand::Resume,
        AvailabilityKey::ConfirmToolChange => MachineCommand::ConfirmToolChange,
        AvailabilityKey::ClearHeightMap => MachineCommand::ClearHeightMap,
        AvailabilityKey::SetTool => MachineCommand::SetTool { tool: 1.0 },
        AvailabilityKey::ChangeTool => MachineCommand::ChangeTool { tool: 1.0 },
        _ => return None,
    };
    Some(command)
}

/// The operation behind one of the machine's other requests' availability entries.
pub fn operation(key: AvailabilityKey) -> Option<Operation> {
    Some(match key {
        AvailabilityKey::Run => Operation::Run,
        AvailabilityKey::ReadAnchors => Operation::ReadAnchors,
        AvailabilityKey::WriteAnchors => Operation::WriteAnchors,
        AvailabilityKey::ReadConfiguration => Operation::ReadConfiguration,
        AvailabilityKey::WriteConfiguration => Operation::WriteConfiguration,
        AvailabilityKey::ReadHeightMap => Operation::ReadHeightMap,
        AvailabilityKey::ReadSwitches => Operation::ReadSwitches,
        AvailabilityKey::Stop => Operation::Stop,
        AvailabilityKey::Reset => Operation::Reset,
        AvailabilityKey::Console => Operation::Console,
        _ => return None,
    })
}

fn to_availability(admission: Admission) -> Availability {
    match admission {
        Admission::Allow => Availability::allowed(),
        Admission::Defer(reason) => {
            Availability { allowed: true, deferred: true, pending: false, reason: Some(reason.into()) }
        }
        Admission::Refuse(reason) => Availability::unavailable(reason),
    }
}

pub fn availability(context: &AdmissionContext<'_>) -> BTreeMap<AvailabilityKey, Availability> {
    AvailabilityKey::ALL
        .into_iter()
        .map(|key| {
            let admission = match (representative(key, context.telemetry, context.limits), operation(key)) {
                (Some(command), _) => admit(AdmissionRequest::Command(&command), context),
                (None, Some(operation)) => admit(AdmissionRequest::Operation(operation), context),
                (None, None) => Admission::Refuse("Not available.".into()),
            };
            (key, to_availability(admission))
        })
        .collect()
}
