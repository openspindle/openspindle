//! Why the machine, its connection or what it stores refuses a request now.

use serde::{Deserialize, Serialize};

/// Why the machine, its connection or what it stores refuses a request now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "machine", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MachineReason {
    /// "Connect a machine first."
    ConnectFirst,
    /// "The machine has not reported its state yet."
    StateNotReported,
    /// "The machine has not reported its position."
    PositionNotReported,
    /// "Wait for the machine to be idle."
    WaitIdle,
    WaitFor {
        task: String,
    },
    Alarm {
        code: Option<String>,
    },
    /// "Not available."
    NotAvailable,
    /// "The connection was lost."
    ConnectionLost,
    /// "The connection was lost during the run."
    ConnectionLostInRun,
    /// "Connecting…"
    Connecting,
    /// "Connected."
    Connected,
    /// "Another app is connected to it."
    OtherApp,
    /// "Searching for machines…"
    Searching,
    /// "A job is running."
    JobRunning,
    /// "The job is still running."
    JobStillRunning,
    /// "There is no job to dismiss."
    NoJobToDismiss,
    /// "This machine doesn't report its travel."
    NoTravel,
    /// "Outside the machine's travel."
    OutsideTravel,
    /// "Home the machine before running a program: its position may have changed."
    HomeFirst,
    /// "Only the user's own run puts the work offset back."
    OnlyUserRestores,
    /// "Reading anchors…"
    ReadingAnchors,
    /// "Wait for the anchors to be read."
    WaitAnchorsRead,
    /// "Writing anchors…"
    WritingAnchors,
    /// "Wait for the anchors to be written."
    WaitAnchorsWritten,
    /// "Read the anchors first."
    ReadAnchorsFirst,
    /// "Read the machine's anchors first."
    ReadMachineAnchorsFirst,
    /// "The anchors are being edited."
    AnchorsEditing,
    /// "Edit the anchors first."
    EditAnchorsFirst,
    /// "The anchors are unchanged."
    AnchorsUnchanged,
    /// "A probe anchor cannot be made."
    ProbeAnchorUnavailable,
    /// "There is no project to probe an anchor in."
    NoProjectForAnchor,
    /// "Reading configuration…"
    ReadingConfiguration,
    /// "Wait for the configuration to be saved."
    WaitConfigurationSaved,
    /// "Read the configuration first."
    ReadConfigurationFirst,
    /// "Reload the configuration first."
    ReloadConfigurationFirst,
    /// "The connection changed. Reload the configuration before saving."
    ConnectionChanged,
    /// "Reading the height map…"
    ReadingHeightMap,
    /// "That saved position is no longer in the project."
    SavedPositionGone,
    /// "Saved without its machine."
    SavedWithoutMachine,
    /// "Saved on another machine."
    SavedOnOtherMachine,
    /// "Enter whole minutes from 0 to 1440."
    WholeMinutes,
    /// "The preferences are still being read. Try again."
    PreferencesReading,
    /// "Wait for the switches to be read."
    SwitchesReading,
    SwitchesUnread {
        error: String,
    },
    FindingFailed {
        error: String,
    },
    /// "The machine request stopped unexpectedly: it may have run. Check the machine."
    RequestStopped,
    SimulatorBedUnset {
        error: String,
    },
    SimulatorNotRunning {
        message: String,
    },
    SimulatorSpeedUnchanged {
        error: String,
    },
    SavedAnchorAs {
        name: String,
    },
    /// "Anchors written to the machine."
    AnchorsWritten,
    /// "Reset the machine for its own moves to use it."
    ResetForAnchor,
    /// "Reset the machine for its own moves to use them."
    ResetForAnchors,
    /// A console line the machine's program rules refuse, as its rule says what goes wrong.
    LineBreaksRule {
        problem: String,
    },
}
