//! Why an interactive run (a flow) refuses a step, or how it ended, as views say it.

use openspindle_ports::FlowReason;

/// A flow reason as a sentence.
pub(crate) fn flow_text(reason: &FlowReason) -> String {
    match reason {
        FlowReason::StopFirst => "Stop the run first.".to_owned(),
        FlowReason::Started => "The run has started.".to_owned(),
        FlowReason::PickOnMoveProbe => "Pick the start on the Move Probe step.".to_owned(),
        FlowReason::NoPlannedStart => "This run has no planned start: Pick where it starts.".to_owned(),
        FlowReason::FirstStep => "This is the first step.".to_owned(),
        FlowReason::LastStep => "This is the last step.".to_owned(),
        FlowReason::ChooseOnChooseStep => "Choose on the Choose step.".to_owned(),
        FlowReason::NotAChoice => "That is not one of the choices.".to_owned(),
        FlowReason::ChangeOnParametersStep => "Change values on the Parameters step.".to_owned(),
        FlowReason::NoSuchValue => "The run has no such value.".to_owned(),
        FlowReason::KeepAbove { millimetres } => format!("Keep at least {millimetres} mm above the point."),
        FlowReason::MoveOnPositionStep => "Move to a picked point on the Position step.".to_owned(),
        FlowReason::RunOnLastStep => "Run on the last step.".to_owned(),
        FlowReason::Preparing => "The program is still being prepared.".to_owned(),
        FlowReason::Ended => "The run has ended.".to_owned(),
        FlowReason::OperationGone => "That operation is no longer on the setup.".to_owned(),
        FlowReason::ToolUnchangeable => "The tool cannot be changed now.".to_owned(),
        FlowReason::LoadingTool { number, label } => format!("Loading T{number} {label}…"),
        FlowReason::ChooseFirst => "Choose one first.".to_owned(),
        FlowReason::NoAsker => "The run has no one who asked for it.".to_owned(),
        FlowReason::Stopped => "The run was stopped.".to_owned(),
        FlowReason::TouchesPreparing => "The touches are still being prepared.".to_owned(),
        FlowReason::OnlyUserSendsTouches => "Only the user's own Run sends the touches.".to_owned(),
        FlowReason::NoRunOpen => "No interactive run is open.".to_owned(),
        FlowReason::ContactsFitNothing => {
            "The contacts fit no line or rectangle: check the probe's ball diameter and the touches."
                .to_owned()
        }
        FlowReason::Running => "The run is going.".to_owned(),
        FlowReason::EdgeNotOnSetup => {
            "The edge this straightness inspection measures is not on the setup: choose another edge."
                .to_owned()
        }
        FlowReason::NotEligible => "Not a probing operation that can run on its own.".to_owned(),
        FlowReason::NotInteractiveStrategy => "This probing strategy does not run interactively.".to_owned(),
        FlowReason::SetupGone => "That setup is no longer in the project.".to_owned(),
        FlowReason::NotPicked => "Pick a point first.".to_owned(),
        FlowReason::SetterNotOfTool => {
            "The tool setter has not measured the tool in the spindle, so its height above the point is not known: measure it with Tool Change, then move again."
                .to_owned()
        }
        FlowReason::NoMachinePoint => {
            "The picked point has no machine position: read the machine's anchors and the tool setter first."
                .to_owned()
        }
        FlowReason::NoProbe => "The tool library has no probe.".to_owned(),
        FlowReason::NoWorkOffset => "The machine reports no work offset to keep.".to_owned(),
        FlowReason::Restoring => "Wait for the work offset to be put back.".to_owned(),
        FlowReason::OperationCannotRun => {
            "The interactive run ended: its operation can no longer run on its own.".to_owned()
        }
        FlowReason::StrategyCannotRun => {
            "The interactive run ended: its strategy can no longer run on this setup.".to_owned()
        }
        FlowReason::NoSetupForProbing => "There is no setup to add probing to.".to_owned(),
        FlowReason::TouchesNotMade => "The touches could not be made.".to_owned(),
        FlowReason::NotCompiled => "The program could not be compiled.".to_owned(),
        FlowReason::Cancelled => "The run was cancelled.".to_owned(),
        FlowReason::NotSent => "The run was not sent.".to_owned(),
        FlowReason::WorkOffsetAt { at } => match at {
            Some(at) => format!("The machine reports the work offset at {}.", axes(*at)),
            None => "The machine reports no work offset.".to_owned(),
        },
        FlowReason::Interrupted => "Interrupted before the work offset was put back.".to_owned(),
        FlowReason::WorkOffsetMoved { now, before } => match now {
            Some(now) => {
                format!(
                    "The work offset is now {} from the probing; it was {} before.",
                    axes(*now),
                    axes(*before)
                )
            }
            None => format!("The work offset was {} before the probing.", axes(*before)),
        },
        FlowReason::JobLost => "The machine lost the run's job.".to_owned(),
        FlowReason::EndUnchecked => "The run's end could not be checked: check the machine.".to_owned(),
        FlowReason::Failed => "The run failed.".to_owned(),
    }
}

/// A machine position as a run's words give it: "X12.5 Y0 Z-3".
fn axes([x, y, z]: [f64; 3]) -> String {
    format!("X{} Y{} Z{}", millimetres(x), millimetres(y), millimetres(z))
}

/// Millimetres to a micrometre, without trailing zeros or −0.
fn millimetres(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    match rounded == 0.0 {
        true => "0".to_owned(),
        false => format!("{rounded}"),
    }
}
