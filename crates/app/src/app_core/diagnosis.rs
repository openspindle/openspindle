//! Machine diagnosis: the findings the diagnosis port makes of each snapshot and the switches as
//! last read, and Read switches. A read counts while the connection and the machine's state stay
//! as they were: a machine that unlocked or homed since may read otherwise.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::MachineReason;

use openspindle_ports::SwitchReport;

/// The connection and the machine state (with its alarm) a switch read holds in.
type ReadIn = (Option<String>, String);

/// What the snapshot says the machine is in, for its switch reads.
fn read_in(snapshot: &MachineSnapshot) -> ReadIn {
    let state = snapshot.telemetry.as_ref().map_or_else(String::new, |telemetry| {
        format!(
            "{:?}:{}",
            telemetry.state,
            telemetry.alarm_code().map_or_else(String::new, |alarm| alarm.to_string())
        )
    });
    (snapshot.connection.id.clone(), state)
}

impl Core {
    /// Read switches: one read at a time, its report kept for the state it was read in.
    pub(super) fn diagnosis(&mut self, cmd: MachineCmd) {
        if !matches!(cmd, MachineCmd::ReadSwitches) {
            return;
        }
        if self.state.diagnosis.reading {
            return self.refuse_with(MachineReason::SwitchesReading);
        }
        let read_in = read_in(&self.state.machine.snapshot);
        let task = self.new_task("Read switches");
        self.state.diagnosis.reading = true;
        let machine = self.services.machine.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let read = tokio::spawn(async move { machine.read_switches().await });
            // A read that panicked still ends, so Read switches never stays pending.
            let result = read.await.unwrap_or_else(|error| {
                Err(MachineError::Rejected(format!("The switch read stopped unexpectedly: {error}")))
            });
            inbox.post(Event::Done(Box::new(move |core| core.switches_read(task, read_in, result)))).await;
        });
    }

    /// A switch read's result: kept while the machine is still as it was read in, and the
    /// findings made again.
    fn switches_read(&mut self, task: TaskId, read: ReadIn, result: Result<SwitchReport, MachineError>) {
        self.state.diagnosis.reading = false;
        match result {
            Ok(report) => {
                self.finish_task(task, TaskStatus::Succeeded);
                self.state.diagnosis.switches = Some(report);
                self.state.diagnosis.read_in = Some(read);
            }
            Err(error) => {
                self.finish_task(task, machine_status(&error));
                self.notice(NoticeLevel::Error, MachineReason::SwitchesUnread { error: error.to_string() });
            }
        }
        self.diagnose();
    }

    /// Diagnoses the machine as the snapshot shows it, with the switches while their read holds.
    pub(super) fn diagnose(&mut self) {
        let snapshot = self.state.machine.snapshot.clone();
        let diagnosis = &mut self.state.diagnosis;
        if diagnosis.read_in.as_ref().is_some_and(|read| *read != read_in(&snapshot)) {
            diagnosis.switches = None;
            diagnosis.read_in = None;
        }
        let findings = self.services.diagnosis.diagnose(&snapshot, diagnosis.switches.as_ref());
        if *diagnosis.findings != findings {
            diagnosis.findings = Arc::new(findings);
        }
    }
}
