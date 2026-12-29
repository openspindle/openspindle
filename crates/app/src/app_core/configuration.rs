//! The machine's configuration file: reading it, and saving a change to it. A save changes the
//! machine's settings: it is sent once, only as asked (an agent's after the user approved it),
//! and never retried. The machine marks a restart as needed itself (`Connection::restart_needed`).

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::availability::configuration::target_of;
use crate::state::{ConfigurationOp, ConfigurationTarget};
use openspindle_ports::{AvailabilityKey, FirmwareConfiguration, WriteConfigurationResult};

/// How a configuration read or save ended.
enum Done {
    Read(Result<FirmwareConfiguration, MachineError>),
    Write(ConfigurationTarget, Result<WriteConfigurationResult, MachineError>),
}

impl Core {
    pub(super) fn configuration(&mut self, cmd: MachineCmd) {
        match cmd {
            MachineCmd::ReadConfiguration => match self.state.configuration.pending_op(&self.state.tasks) {
                // The read under way answers this one too.
                Some(ConfigurationOp::Read) => {}
                _ => self.read_configuration(),
            },
            MachineCmd::WriteConfiguration(request) => {
                let target = target_of(&request.change);
                let machine = self.services.machine.clone();
                let inbox = self.inbox.clone();
                let task = self.new_task("Save configuration");
                self.state.configuration.start(task, ConfigurationOp::Write(target.clone()));
                self.state.machine.in_flight = Some((task, "Save configuration"));
                self.spawn_machine(task, async move {
                    let result = Done::Write(target, machine.write_configuration(request).await);
                    inbox
                        .post(Event::Done(Box::new(move |core| core.configuration_done(task, result))))
                        .await;
                });
            }
            _ => {}
        }
    }

    fn read_configuration(&mut self) {
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task("Read configuration");
        self.state.configuration.start(task, ConfigurationOp::Read);
        self.spawn_machine(task, async move {
            let result = Done::Read(machine.read_configuration().await);
            inbox.post(Event::Done(Box::new(move |core| core.configuration_done(task, result)))).await;
        });
    }

    /// Reads the configuration once per connection, as soon as the machine allows it. A read
    /// moves nothing; a failed one is not tried again on the same connection.
    pub(super) fn configuration_snapshot(&mut self) {
        let snapshot = &self.state.machine.snapshot;
        let Some(connection) = snapshot.connection.id.clone() else { return };
        let view = &self.state.configuration;
        if !snapshot.features.is_some_and(|features| features.configuration)
            || view.read_for.as_deref() == Some(connection.as_str())
            || !snapshot.availability_of(AvailabilityKey::ReadConfiguration).allowed
            || view.pending_op(&self.state.tasks).is_some()
        {
            return;
        }
        self.state.configuration.read_for = Some(connection);
        self.read_configuration();
    }

    /// A read or save ended: the configuration it returned replaces an older one; a failure is
    /// kept for the editor (when it is still the pending one), and every save's outcome for the
    /// fields that wrote it.
    fn configuration_done(&mut self, task: TaskId, done: Done) {
        if self.state.machine.in_flight.is_some_and(|(running, _)| running == task) {
            self.state.machine.in_flight = None;
        }
        let by_user = self.tasks.started.get(&task).is_some_and(|count| *count != self.tasks.interrupts);
        let current = self.state.configuration.end(task).is_some();
        let (change, result) = match done {
            Done::Read(result) => (None, result.map(|configuration| (configuration, None))),
            Done::Write(target, result) => {
                (Some(target), result.map(|written| (written.configuration, Some(written.after_restart))))
            }
        };
        match result {
            Ok((configuration, saved)) => {
                self.finish_task(task, TaskStatus::Succeeded);
                let view = &mut self.state.configuration;
                let newer = view
                    .configuration
                    .as_ref()
                    .is_none_or(|known| known.fetched_at <= configuration.fetched_at);
                if newer {
                    view.set_configuration(configuration);
                }
                if current {
                    view.saved = saved;
                }
                match change {
                    Some(change) => view.last_write = Some((change, Ok(()))),
                    // Read again: a save that failed may be tried anew.
                    None => {
                        if matches!(view.last_write, Some((_, Err(_)))) {
                            view.last_write = None;
                        }
                    }
                }
            }
            Err(error) => {
                self.finish_task(task, machine_status(&error));
                if matches!(error, MachineError::Cancelled) && by_user {
                    return;
                }
                let message = match &error {
                    MachineError::Unverified(message) => {
                        format!(
                            "It may have been saved: reload the configuration before trying again. {message}"
                        )
                    }
                    error => error.to_string(),
                };
                let view = &mut self.state.configuration;
                if let Some(change) = change {
                    view.last_write = Some((change, Err(message.clone())));
                }
                if current {
                    view.error = Some(message);
                }
            }
        }
    }
}
