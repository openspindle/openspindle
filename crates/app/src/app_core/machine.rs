//! Machine commands: Stop first and never queued, then the rest gated by availability and the
//! in-flight gate, each a task whose result comes back as a notice. Nothing is retried.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::MachineReason;

impl Core {
    /// Counts a Stop, Disconnect, Connect or Reset, so a Run not yet handed over never starts,
    /// and ends an interactive run's restore not yet confirmed: nothing is sent after it.
    pub(super) fn interrupt_runs(&mut self) {
        *lock(&self.tasks.stops) += 1;
        self.flow_restore_interrupted();
    }

    /// Sends Stop at once, before anything else: never gated or queued.
    pub(super) fn send_stop(&mut self, origin: Origin) -> TaskId {
        // Before the Stop is spawned: a Run not yet handed over sees it and does not run.
        self.interrupt_runs();
        if origin.is_user() {
            self.tasks.interrupts += 1;
        }
        self.clear_command_feedback();
        let task = self.new_task_as(origin, "Stop");
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.spawn_machine(task, async move {
            let result = machine.stop().await;
            inbox.post(Event::Machine { task, op: MachineOp::Stop, result }).await;
        });
        task
    }

    pub(super) fn machine(&mut self, cmd: MachineCmd) {
        if matches!(cmd, MachineCmd::Stop) {
            let origin = self.exec.as_ref().map(|exec| exec.origin.clone()).unwrap_or_default();
            let task = self.send_stop(origin);
            if let Some(exec) = &mut self.exec {
                exec.task = Some(task);
            }
            return;
        }
        let availability = availability(&self.state, &Command::Machine(cmd.clone()));
        if !availability.allowed {
            return self.refuse(availability);
        }
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        match cmd {
            MachineCmd::Stop => {}
            MachineCmd::DismissJob => self.dismiss_job(),
            MachineCmd::ReadAnchors | MachineCmd::WriteAnchors(_) => self.anchors(cmd),
            MachineCmd::ReadHeightMap => self.height_map(),
            MachineCmd::ReadSwitches => self.diagnosis(cmd),
            MachineCmd::ReadConfiguration | MachineCmd::WriteConfiguration(_) => self.configuration(cmd),
            MachineCmd::Discover => self.discover(),
            MachineCmd::Connect(request) => {
                // A waiting Run never goes to another machine.
                self.interrupt_runs();
                let task = self.new_task("Connect");
                self.spawn_machine(task, async move {
                    let result = machine.connect(request.clone()).await;
                    inbox.post(Event::Machine { task, op: MachineOp::Connect(request), result }).await;
                });
            }
            MachineCmd::Disconnect(request) => {
                self.interrupt_runs();
                if self.exec.as_ref().is_none_or(|exec| exec.origin.is_user()) {
                    self.tasks.interrupts += 1;
                }
                let task = self.new_task("Disconnect");
                self.spawn_machine(task, async move {
                    let result = machine.disconnect(request).await;
                    inbox.post(Event::Machine { task, op: MachineOp::Disconnect, result }).await;
                });
            }
            MachineCmd::Command(command) => {
                self.clear_command_feedback();
                // The tool chosen in the library to load is loaded now: the card follows the
                // machine again.
                if matches!(
                    command,
                    openspindle_ports::MachineCommand::SetTool { .. }
                        | openspindle_ports::MachineCommand::ChangeTool { .. }
                ) {
                    self.state.device.tool_pick = None;
                }
                let task = self.new_task(command.kind().label());
                self.send_command(task, command);
            }
            MachineCmd::ConsoleLine(line) => {
                let task = self.new_task("Console");
                self.state.machine.in_flight = Some((task, "the console line"));
                self.spawn_machine(task, async move {
                    let result = machine.console_line(line).await;
                    inbox.post(Event::Machine { task, op: MachineOp::ConsoleLine, result }).await;
                });
            }
            MachineCmd::Reset { confirmed: false } => {
                self.state.shell.dialog = Some(Dialog::ConfirmReset);
            }
            MachineCmd::Reset { confirmed: true } => {
                // A waiting Run never goes to a restarting machine.
                self.interrupt_runs();
                if matches!(self.state.shell.dialog, Some(Dialog::ConfirmReset)) {
                    self.state.shell.dialog = None;
                }
                self.clear_command_feedback();
                let task = self.new_task("Reset");
                self.state.machine.in_flight = Some((task, "Reset"));
                self.spawn_machine(task, async move {
                    let result = machine.reset().await;
                    inbox.post(Event::Machine { task, op: MachineOp::Reset, result }).await;
                });
            }
            MachineCmd::Run => {
                let (data, _) = match playable(&self.state) {
                    Ok(ready) => ready,
                    Err(reason) => return self.refuse_with(reason),
                };
                let outline = &self.state.workspace.outline;
                let name = outline.selected_setup().map_or_else(
                    || outline.name.clone(),
                    |plate| format!("{} – {}", outline.name, plate.label),
                );
                // A fresh UUID per Run: the controller never replays a used id.
                let id = uuid::Uuid::new_v4().to_string();
                if let Some(plate) = outline.selected.clone() {
                    self.state.job.last_run = Some(RunRecord { id: id.clone(), setup: plate });
                }
                let start = super::run::start_line(&self.state);
                let request = super::run::run_request(&self.state, id.clone(), name, &data);
                self.begin_session(&id, &data, start);
                self.state.job.start = None;
                self.send_run(request, data.simulated_bed);
            }
        }
    }

    /// Sends `command` as the user's: what their command does, for one the app sends after a
    /// click of theirs (an interactive run's restore). Its task, or why not. It takes only the
    /// user's origin (any other is logged and refused, as it skips the agent policy and
    /// approval) and passes the same availability as the user's command, the in-flight gate
    /// with it; refused, nothing is sent.
    pub(super) fn machine_command_as(
        &mut self,
        origin: Origin,
        command: openspindle_ports::MachineCommand,
    ) -> Result<TaskId, Reason> {
        if !origin.is_user() {
            log::error!("Refused {} for {origin:?}: only the user's click sends it.", command.kind().label());
            return Err(MachineReason::OnlyUserRestores.into());
        }
        let allowed = availability(&self.state, &Command::Machine(MachineCmd::Command(command.clone())));
        if !allowed.allowed {
            return Err(allowed.reason.unwrap_or_else(|| MachineReason::NotAvailable.into()));
        }
        self.clear_command_feedback();
        let task = self.new_task_as(origin, command.kind().label());
        self.send_command(task, command);
        Ok(task)
    }

    /// Sends `command` as `task`: in flight until it is answered.
    fn send_command(&mut self, task: TaskId, command: openspindle_ports::MachineCommand) {
        let label = command.kind().label();
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.origin_sent(&command, task);
        self.state.machine.in_flight = Some((task, label));
        self.spawn_machine(task, async move {
            let result = machine.command(command).await;
            inbox.post(Event::Machine { task, op: MachineOp::Command(label), result }).await;
        });
    }

    /// A new command, Reset or Stop clears the error the last one left on the Device page.
    fn clear_command_feedback(&mut self) {
        self.state.device.command_error = None;
    }

    /// "Unlocked", for a while (Unlock's success toast).
    fn unlocked(&mut self) {
        log::info!("Unlocked");
        let notice = Notice {
            expires_after: Some(Duration::from_secs(4)),
            description: Some(MachineReason::HomeFirst.into()),
            ..Notice::new(NoticeId(self.next_notice), NoticeLevel::Info, "Unlocked")
        };
        self.next_notice += 1;
        let notices = &mut self.state.notices;
        notices.push_back(notice);
        while notices.len() > NOTICE_CAPACITY {
            notices.pop_front();
        }
    }

    /// Looks for devices on the network (passive: nothing is sent to a machine).
    pub(super) fn discover(&mut self) {
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.state.machine.discovering = true;
        let task = self.new_task("Find machines");
        self.spawn_machine(task, async move {
            let result = machine.discover().await;
            inbox.post(Event::Discovered { task, result }).await;
        });
    }

    /// A machine request ended. Nothing is retried: a confirmation goes back to the user.
    /// `by_user`: the user sent Stop or Disconnect while it ran.
    pub(super) fn machine_done(&mut self, op: MachineOp, result: Result<(), MachineError>, by_user: bool) {
        let label = op.label();
        match (op, result) {
            (MachineOp::Connect(_), Ok(())) => {
                if matches!(self.state.shell.dialog, Some(Dialog::Connect | Dialog::ConfirmConnect(_))) {
                    self.state.shell.dialog = None;
                }
            }
            (MachineOp::Disconnect, Ok(())) => {
                if matches!(self.state.shell.dialog, Some(Dialog::ConfirmDisconnect(_))) {
                    self.state.shell.dialog = None;
                }
            }
            (MachineOp::Command(label), Ok(()))
                if label == openspindle_ports::MachineCommand::Unlock.kind().label() =>
            {
                self.unlocked();
            }
            (_, Ok(())) => {}
            (MachineOp::Connect(request), Err(MachineError::ConfirmationRequired))
                if request.confirmed != Some(true) =>
            {
                self.state.shell.dialog =
                    Some(Dialog::ConfirmConnect(ConnectRequest { confirmed: Some(true), ..request }));
            }
            (MachineOp::Disconnect, Err(MachineError::ConfirmationRequired)) => {
                self.state.shell.dialog =
                    Some(Dialog::ConfirmDisconnect(DisconnectRequest { confirmed: Some(true) }));
            }
            // Stopped on purpose before it was sent: nothing to say.
            (MachineOp::RunStopped, _) => {}
            (MachineOp::SimulateBed, Err(MachineError::Cancelled)) if by_user => {}
            (MachineOp::SimulateBed, Err(error)) => {
                self.notice(NoticeLevel::Error, MachineReason::SimulatorBedUnset { error: error.to_string() })
            }
            // Nobody knows whether it ran: never retried, and the user checks first.
            (_, Err(MachineError::Unverified(message))) => self.notice(
                NoticeLevel::Warning,
                format!("{label}: It may have run: check the machine before trying again. {message}"),
            ),
            (_, Err(MachineError::Cancelled)) if by_user => {}
            (_, Err(MachineError::Cancelled)) => {
                self.notice(NoticeLevel::Info, format!("{label} was cancelled."))
            }
            // The Device page's alert shows it, until dismissed or another is sent; a notice
            // only while another page is shown.
            (MachineOp::Command(_) | MachineOp::Reset | MachineOp::Stop, Err(error)) => {
                let message = format!("{label}: {error}");
                self.state.device.command_error = Some(message.clone());
                if self.state.shell.page != Page::Device {
                    self.notice(NoticeLevel::Error, message)
                }
            }
            (_, Err(error)) => self.notice(NoticeLevel::Error, format!("{label}: {error}")),
        }
    }
}

/// The stops counter, also when a thread panicked holding it.
pub(super) fn lock(stops: &Mutex<u64>) -> std::sync::MutexGuard<'_, u64> {
    stops.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How a failed machine request leaves its task.
pub(super) fn machine_status(error: &MachineError) -> TaskStatus {
    match error {
        MachineError::Unverified(message) => TaskStatus::Unverified(message.clone().into()),
        MachineError::Cancelled => TaskStatus::Cancelled,
        error => TaskStatus::Failed(error.to_string().into()),
    }
}
