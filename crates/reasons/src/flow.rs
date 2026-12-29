//! Why an interactive run (a flow) refuses a step, or how it ended.

use serde::{Deserialize, Serialize};

/// Why an interactive run (a flow) refuses a step, or how it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "flow", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FlowReason {
    /// "Stop the run first."
    StopFirst,
    /// "The run has started."
    Started,
    /// "Pick the start on the Move Probe step."
    PickOnMoveProbe,
    /// "This run has no planned start: Pick where it starts."
    NoPlannedStart,
    /// "This is the first step."
    FirstStep,
    /// "This is the last step."
    LastStep,
    /// "Choose on the Choose step."
    ChooseOnChooseStep,
    /// "That is not one of the choices."
    NotAChoice,
    /// "Change values on the Parameters step."
    ChangeOnParametersStep,
    /// "The run has no such value."
    NoSuchValue,
    KeepAbove {
        millimetres: f64,
    },
    /// "Move to a picked point on the Position step."
    MoveOnPositionStep,
    /// "Run on the last step."
    RunOnLastStep,
    /// "The program is still being prepared."
    Preparing,
    /// "The run has ended."
    Ended,
    /// "That operation is no longer on the setup."
    OperationGone,
    /// "The tool cannot be changed now."
    ToolUnchangeable,
    LoadingTool {
        number: i64,
        label: String,
    },
    /// "Choose one first."
    ChooseFirst,
    /// "The run has no one who asked for it."
    NoAsker,
    /// "The run was stopped."
    Stopped,
    /// "The touches are still being prepared."
    TouchesPreparing,
    /// "Only the user's own Run sends the touches."
    OnlyUserSendsTouches,
    /// "No interactive run is open."
    NoRunOpen,
    /// "The contacts fit no line or rectangle: check the probe's ball diameter and the touches."
    ContactsFitNothing,
    /// "The run is going."
    Running,
    /// "The edge this straightness inspection measures is not on the setup: choose another edge."
    EdgeNotOnSetup,
    /// "Not a probing operation that can run on its own."
    NotEligible,
    /// "This probing strategy does not run interactively."
    NotInteractiveStrategy,
    /// "That setup is no longer in the project."
    SetupGone,
    /// "Pick a point first."
    NotPicked,
    /// "The picked point has no machine position: read the machine's anchors and the tool setter first."
    NoMachinePoint,
    /// "The tool setter has not measured the tool in the spindle: …"
    SetterNotOfTool,
    /// "The tool library has no probe."
    NoProbe,
    /// "The machine reports no work offset to keep."
    NoWorkOffset,
    /// "Wait for the work offset to be put back."
    Restoring,
    /// "The interactive run ended: its operation can no longer run on its own."
    OperationCannotRun,
    /// "The interactive run ended: its strategy can no longer run on this setup."
    StrategyCannotRun,
    /// "There is no setup to add probing to."
    NoSetupForProbing,
    /// "The touches could not be made."
    TouchesNotMade,
    /// "The program could not be compiled."
    NotCompiled,
    /// "The run was cancelled."
    Cancelled,
    /// "The run was not sent."
    NotSent,
    WorkOffsetAt {
        at: Option<[f64; 3]>,
    },
    /// "Interrupted before the work offset was put back."
    Interrupted,
    WorkOffsetMoved {
        now: Option<[f64; 3]>,
        before: [f64; 3],
    },
    /// "The machine lost the run's job."
    JobLost,
    /// "The run's end could not be checked: check the machine."
    EndUnchecked,
    /// "The run failed."
    Failed,
}
