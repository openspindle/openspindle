//! What the controller does on its own, without a caller: the reads it makes once a connection
//! allows them (the anchors, the tool setter, the machine's clock), and the order in which they,
//! a job's next part and the deferred reads follow on.

use openspindle_machine_contract::command_rules::{Admission, AdmissionRequest, Operation};
use openspindle_machine_contract::snapshot::ActivityKind;
use openspindle_machine_contract::telemetry::Telemetry;

use crate::core::admission::admit;
use crate::core::errors::MachineErrorCode;
use crate::core::operations::clock::sync_clock;
use crate::core::operations::reads::read_tool_setter;

use super::MachineController;

/// What the controller reads or sets on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AutoRead {
    /// The anchors the firmware stores: once per connection, when the machine first allows
    /// reading them.
    Anchors,
    /// What the tool setter measured: once the anchors were read (on a machine that stores
    /// anchors), and again whenever the status reports another tool or tool offset; only with
    /// the machine idle and free, never while a program runs, and once for each tool and offset
    /// reported, so a failed read is not retried until they change or the machine connects again.
    ToolSetter,
    /// The machine's clock, set once per connection if it is off, when the machine is first idle
    /// with nothing else to do: after the anchors read and any deferred read.
    Clock,
}

/// What follows on once the machine may be free, tried in turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FollowOn {
    /// A job waiting for its next part.
    NextPart,
    /// The oldest read deferred while a program ran.
    Deferred,
    Auto(AutoRead),
}

/// After a status: the anchors, then the tool setter for the tool it reports, the deferred reads,
/// and the clock.
pub(super) const AFTER_STATUS: [FollowOn; 4] = [
    FollowOn::Auto(AutoRead::Anchors),
    FollowOn::Auto(AutoRead::ToolSetter),
    FollowOn::Deferred,
    FollowOn::Auto(AutoRead::Clock),
];

/// After an operation: a job waiting for its next part comes before deferred reads, and they
/// before setting the clock: work after connecting follows on at once, with no snapshot between
/// that shows the machine free.
pub(super) const AFTER_OPERATION: [FollowOn; 3] =
    [FollowOn::NextPart, FollowOn::Deferred, FollowOn::Auto(AutoRead::Clock)];

/// The tool and tool offset a status reports, which the tool setter is read again for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ReportedTool {
    tool: Option<f64>,
    offset: Option<f64>,
}

impl ReportedTool {
    fn of(telemetry: &Telemetry) -> Self {
        Self { tool: telemetry.tool, offset: telemetry.tool_offset }
    }
}

/// What the automatic reads made on this connection.
#[derive(Debug, Default)]
pub(super) struct AutoReads {
    anchors: bool,
    /// The tool and tool offset the status reported when the tool setter was last read for
    /// them; a read waits until they change.
    tool_setter: Option<ReportedTool>,
    clock: bool,
}

impl AutoReads {
    /// The anchors are read again, as the next status allows.
    pub(super) fn read_anchors_again(&mut self) {
        self.anchors = false;
    }

    fn made(&mut self, read: AutoRead, status: Option<&Telemetry>) {
        match read {
            AutoRead::Anchors => self.anchors = true,
            AutoRead::ToolSetter => self.tool_setter = status.map(ReportedTool::of),
            AutoRead::Clock => self.clock = true,
        }
    }
}

impl MachineController {
    /// Starts what follows on, in `order`; `status` is the status it follows on from, if any.
    pub(super) fn follow_on(&self, order: &[FollowOn], status: Option<&Telemetry>) {
        for follow in order {
            match *follow {
                FollowOn::NextPart => self.continue_parts(),
                FollowOn::Deferred => self.schedule_deferred(),
                FollowOn::Auto(read) => self.auto_read(read, status),
            }
        }
    }

    /// Makes an automatic read when it is due and the machine takes it now. The machine is taken
    /// as it starts, so no snapshot shows it free before the read.
    fn auto_read(&self, read: AutoRead, status: Option<&Telemetry>) {
        if self.ready_session().is_none() || !self.admits(read, status) {
            return;
        }
        self.state.borrow_mut().auto_reads.made(read, status);
        let Some(controller) = self.rc() else { return };
        match read {
            AutoRead::Anchors => {
                let read = controller.read_anchors(None);
                tokio::task::spawn_local(async move {
                    let _ = read.await;
                });
            }
            AutoRead::ToolSetter => {
                let Ok((id, context)) =
                    controller.begin_operation(ActivityKind::Inspection, "Reading the tool setter")
                else {
                    return;
                };
                tokio::task::spawn_local(async move {
                    let read = read_tool_setter(&context).await;
                    match read {
                        Ok(reading) => controller.state.borrow_mut().tool_setter = Some(reading),
                        Err(error) => {
                            let mut state = controller.state.borrow_mut();
                            state.tool_setter = None;
                            // Refused because the machine was not idle by the time it was asked
                            // (a tool change still finishing): read again on the next status
                            // that allows it, for the same tool. Anything else waits for another
                            // tool or offset.
                            if error.code == MachineErrorCode::Refused {
                                state.auto_reads.tool_setter = None;
                            }
                            drop(state);
                            log::warn!("Could not read the machine's tool setter: {error}");
                        }
                    }
                    controller.end(id);
                });
            }
            AutoRead::Clock => {
                let Ok((id, context)) =
                    controller.begin_operation(ActivityKind::Inspection, "Setting the clock")
                else {
                    return;
                };
                tokio::task::spawn_local(async move {
                    let synced = sync_clock(&context).await;
                    controller.end(id);
                    if let Err(error) = synced {
                        log::warn!("Could not set the machine's clock: {error}");
                    }
                });
            }
        }
    }

    /// Whether `read` is due and the machine takes it now: the anchors as admission allows
    /// reading them with no operation running; the tool setter and the clock only with no
    /// operation, lockout or deferred read, in a state their firmware admits and with no program
    /// streaming. The tool setter is read on `status`; the clock is set on the latest status.
    fn admits(&self, read: AutoRead, status: Option<&Telemetry>) -> bool {
        let state = self.state.borrow();
        let made = &state.auto_reads;
        let free = state.activity.is_none();
        let quiet = free && state.lockout.is_none() && state.deferred.is_empty();
        match read {
            AutoRead::Anchors => {
                !made.anchors
                    && free
                    && self.with_admission(None, |context| {
                        admit(AdmissionRequest::Operation(Operation::ReadAnchors), context)
                    }) == Admission::Allow
            }
            AutoRead::ToolSetter => {
                let (Some(tool_setter), Some(telemetry)) = (self.adapter.tool_setter(), status) else {
                    return false;
                };
                let anchors_first = self.adapter.anchors().is_some() && !made.anchors;
                !anchors_first
                    && made.tool_setter != Some(ReportedTool::of(telemetry))
                    && quiet
                    && tool_setter.admit(telemetry).is_none()
                    && !self.streaming(Some(telemetry))
            }
            AutoRead::Clock => {
                let latest = self.ready_session().and_then(|session| session.telemetry());
                let (Some(clock), Some(telemetry)) = (self.adapter.clock(), latest) else {
                    return false;
                };
                !made.clock && quiet && clock.admit(&telemetry).is_none() && !self.streaming(Some(&telemetry))
            }
        }
    }
}
