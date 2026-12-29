//! The built-in simulator: its Settings switch and the Device Simulator card's speed.
//! A change shows at once and is undone when the host could not make or keep it; whether the
//! simulator runs follows its port's status, and a failure to run is a notice.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::HostError;
use openspindle_ports::host::{SimulatorPatch, SimulatorSettings, SimulatorStatus};

/// What the simulator's port said.
enum SimulatorEvent {
    /// Its status changed (it started, stopped or failed).
    Status(SimulatorStatus),
    /// A change the user made was applied, or not: the settings it showed before.
    Changed { previous: Option<SimulatorSettings>, speed: bool, result: Result<SimulatorSettings, HostError> },
}

impl Core {
    /// Reads the simulator's settings and status, and follows its status from then on.
    pub(super) fn start_simulator(&mut self) {
        let simulator = self.services.simulator.clone();
        let mut status = simulator.status();
        self.state.simulator.settings = Some(simulator.settings());
        // The status as it is comes as the first change, so a simulator that already failed is
        // a notice too.
        status.mark_changed();
        let inbox = self.inbox.clone();
        self.forwarders.push(self.spawn(async move {
            while status.changed().await.is_ok() {
                let now = status.borrow_and_update().clone();
                inbox
                    .post(Event::Done(Box::new(move |core| {
                        core.simulator_event(SimulatorEvent::Status(now))
                    })))
                    .await;
            }
        }));
    }

    pub(super) fn simulator(&mut self, cmd: DeviceCmd) {
        let (patch, speed) = match cmd {
            DeviceCmd::Simulator(patch) => (patch, false),
            DeviceCmd::SimulatorSpeed(speed) => {
                (SimulatorPatch { speed: Some(speed), ..SimulatorPatch::default() }, true)
            }
            _ => return,
        };
        let previous = self.state.simulator.settings;
        if let Some(settings) = &mut self.state.simulator.settings {
            settings.enabled = patch.enabled.unwrap_or(settings.enabled);
            settings.port = patch.port.unwrap_or(settings.port);
            settings.speed = patch.speed.unwrap_or(settings.speed);
        }
        self.state.simulator.error = None;
        let simulator = self.services.simulator.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            let result = match speed {
                true => match patch.speed {
                    Some(value) => simulator.set_speed(value).await.map(|()| simulator.settings()),
                    None => Ok(simulator.settings()),
                },
                false => simulator.update(patch).await,
            };
            let event = SimulatorEvent::Changed { previous, speed, result };
            inbox.post(Event::Done(Box::new(move |core| core.simulator_event(event)))).await;
        });
        self.io_tasks.push(task);
    }

    fn simulator_event(&mut self, event: SimulatorEvent) {
        match event {
            SimulatorEvent::Status(status) => {
                if let SimulatorStatus::Failed { message } = &status
                    && self.state.simulator.status != status
                {
                    self.notice(
                        NoticeLevel::Warning,
                        MachineReason::SimulatorNotRunning { message: message.clone() },
                    );
                }
                self.state.simulator.status = status;
            }
            SimulatorEvent::Changed { previous, speed, result } => match result {
                Ok(settings) => self.state.simulator.settings = Some(settings),
                Err(error) => {
                    self.state.simulator.settings = previous;
                    self.state.simulator.error = Some(match speed {
                        true => MachineReason::SimulatorSpeedUnchanged { error: error.to_string() }.into(),
                        false => ProjectReason::SettingUnsaved { error: error.to_string() }.into(),
                    });
                }
            },
        }
    }
}
