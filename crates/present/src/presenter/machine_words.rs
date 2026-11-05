//! Why the machine, its connection or what it stores refuses a request now, as views say it.

use openspindle_ports::MachineReason;

/// A machine reason as a sentence.
pub(crate) fn machine_text(reason: &MachineReason) -> String {
    match reason {
        MachineReason::ConnectFirst => "Connect a machine first.".to_owned(),
        MachineReason::StateNotReported => "The machine has not reported its state yet.".to_owned(),
        MachineReason::PositionNotReported => "The machine has not reported its position.".to_owned(),
        MachineReason::WaitIdle => "Wait for the machine to be idle.".to_owned(),
        MachineReason::WaitFor { task } => format!("Wait for {task} to finish."),
        MachineReason::Alarm { code } => match code {
            Some(code) => format!("The machine is in alarm ({code})."),
            None => "The machine is in alarm.".to_owned(),
        },
        MachineReason::NotAvailable => "Not available.".to_owned(),
        MachineReason::ConnectionLost => "The connection was lost.".to_owned(),
        MachineReason::ConnectionLostInRun => "The connection was lost during the run.".to_owned(),
        MachineReason::Connecting => "Connecting…".to_owned(),
        MachineReason::Connected => "Connected.".to_owned(),
        MachineReason::OtherApp => "Another app is connected to it.".to_owned(),
        MachineReason::Searching => "Searching for machines…".to_owned(),
        MachineReason::JobRunning => "A job is running.".to_owned(),
        MachineReason::JobStillRunning => "The job is still running.".to_owned(),
        MachineReason::NoJobToDismiss => "There is no job to dismiss.".to_owned(),
        MachineReason::NoTravel => "This machine doesn't report its travel.".to_owned(),
        MachineReason::OutsideTravel => "Outside the machine's travel.".to_owned(),
        MachineReason::HomeFirst => {
            "Home the machine before running a program: its position may have changed.".to_owned()
        }
        MachineReason::OnlyUserRestores => "Only the user's own run puts the work offset back.".to_owned(),
        MachineReason::ReadingAnchors => "Reading anchors…".to_owned(),
        MachineReason::WaitAnchorsRead => "Wait for the anchors to be read.".to_owned(),
        MachineReason::WritingAnchors => "Writing anchors…".to_owned(),
        MachineReason::WaitAnchorsWritten => "Wait for the anchors to be written.".to_owned(),
        MachineReason::ReadAnchorsFirst => "Read the anchors first.".to_owned(),
        MachineReason::ReadMachineAnchorsFirst => "Read the machine's anchors first.".to_owned(),
        MachineReason::AnchorsEditing => "The anchors are being edited.".to_owned(),
        MachineReason::EditAnchorsFirst => "Edit the anchors first.".to_owned(),
        MachineReason::AnchorsUnchanged => "The anchors are unchanged.".to_owned(),
        MachineReason::ProbeAnchorUnavailable => "A probe anchor cannot be made.".to_owned(),
        MachineReason::NoProjectForAnchor => "There is no project to probe an anchor in.".to_owned(),
        MachineReason::ReadingConfiguration => "Reading configuration…".to_owned(),
        MachineReason::WaitConfigurationSaved => "Wait for the configuration to be saved.".to_owned(),
        MachineReason::ReadConfigurationFirst => "Read the configuration first.".to_owned(),
        MachineReason::ReloadConfigurationFirst => "Reload the configuration first.".to_owned(),
        MachineReason::ConnectionChanged => {
            "The connection changed. Reload the configuration before saving.".to_owned()
        }
        MachineReason::ReadingHeightMap => "Reading the height map…".to_owned(),
        MachineReason::SavedPositionGone => "That saved position is no longer in the project.".to_owned(),
        MachineReason::SavedWithoutMachine => "Saved without its machine.".to_owned(),
        MachineReason::SavedOnOtherMachine => "Saved on another machine.".to_owned(),
        MachineReason::WholeMinutes => "Enter whole minutes from 0 to 1440.".to_owned(),
        MachineReason::PreferencesReading => "The preferences are still being read. Try again.".to_owned(),
        MachineReason::SwitchesReading => "Wait for the switches to be read.".to_owned(),
        MachineReason::SwitchesUnread { error } => format!("Read switches: {error}"),
        MachineReason::FindingFailed { error } => format!("Finding machines failed: {error}"),
        MachineReason::RequestStopped => {
            "The machine request stopped unexpectedly: it may have run. Check the machine.".to_owned()
        }
        MachineReason::SimulatorBedUnset { error } => format!("The simulator's bed couldn't be set: {error}"),
        MachineReason::SimulatorNotRunning { message } => format!("The simulator is not running. {message}"),
        MachineReason::SimulatorSpeedUnchanged { error } => {
            format!("The speed could not be changed: {error}")
        }
        MachineReason::LineBreaksRule { problem } => problem.clone(),
        MachineReason::SavedAnchorAs { name } => format!("Saved as {name}."),
        MachineReason::AnchorsWritten => "Anchors written to the machine.".to_owned(),
        MachineReason::ResetForAnchor => "Reset the machine for its own moves to use it.".to_owned(),
        MachineReason::ResetForAnchors => "Reset the machine for its own moves to use them.".to_owned(),
    }
}
