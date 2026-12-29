//! Zeroing and Set work offset: the Zero question closes as its Zero is sent; the Set
//! origin dialog closes once its SetWorkOffset succeeds, with a notice saying where work X0 Y0 is,
//! and stays open with what was entered when it fails (the error is a notice).

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::MachineCommand;

impl Core {
    /// A machine command was sent as `task`: the Zero question for the same axes closes, and a
    /// SetWorkOffset from the Set work offset dialog is awaited.
    pub(super) fn origin_sent(&mut self, command: &MachineCommand, task: TaskId) {
        match (&self.state.shell.dialog, command) {
            (Some(Dialog::ConfirmZero(asked)), MachineCommand::Zero { axes }) if asked == axes => {
                self.state.shell.dialog = None;
            }
            (Some(Dialog::SetWorkOffset), MachineCommand::SetWorkOffset { x, y, z: None }) => {
                self.state.device.origin_sent = Some((task, [*x, *y]));
            }
            _ => {}
        }
    }

    /// Machine task `task` ended: when it was the awaited SetWorkOffset and it succeeded, the
    /// dialog closes and says where work X0 Y0 is.
    pub(super) fn origin_done(&mut self, task: TaskId, result: &Result<(), MachineError>) {
        let Some((sent, [x, y])) = self.state.device.origin_sent else { return };
        if sent != task {
            return;
        }
        self.state.device.origin_sent = None;
        if result.is_err() {
            return;
        }
        if matches!(self.state.shell.dialog, Some(Dialog::SetWorkOffset)) {
            self.state.shell.dialog = None;
        }
        self.notice(NoticeLevel::Info, ProjectReason::WorkOriginAt { x, y });
    }
}
