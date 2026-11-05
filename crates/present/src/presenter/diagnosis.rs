//! Machine diagnosis: the findings diagnosis made of the machine,
//! and their resolutions as machine actions, each enabled as the app's availability says.

use openspindle_app::{AppState, Command, MachineCmd};
use openspindle_ports::{FindingLevel, MachineCommand, Resolution};

use super::{action, machine};
use crate::icon::IconId;
use crate::vm::{ActionVm, AlertVm, DiagnosisVm, Severity};

pub(super) fn vm(state: &AppState) -> DiagnosisVm {
    let findings = state
        .diagnosis
        .findings
        .iter()
        .map(|finding| {
            // Anything short of an error shows as a warning.
            let severity = match finding.level {
                FindingLevel::Error => Severity::Error,
                FindingLevel::Warning | FindingLevel::Info => Severity::Warning,
            };
            AlertVm::of(severity, Some(finding.title.clone()), None)
                .with_body(finding.detail.lines().map(str::to_owned).collect())
                .with_actions(
                    finding.resolutions.iter().map(|resolution| resolve(state, resolution)).collect(),
                )
        })
        .collect();
    DiagnosisVm { findings }
}

/// A resolution as a machine action: a command's icon as the Device page shows it, pending while
/// it is sent and not yet answered.
fn resolve(state: &AppState, resolution: &Resolution) -> ActionVm {
    match resolution {
        Resolution::Command { label, command, .. } => {
            let icon = match command {
                MachineCommand::Unlock => IconId::LockOpen,
                MachineCommand::Home => IconId::House,
                _ => IconId::Play,
            };
            action(state, label, machine(command.clone())).with_icon(icon)
        }
        Resolution::Reset { label } => {
            action(state, label, Command::Machine(MachineCmd::Reset { confirmed: false }))
                .with_icon(IconId::RotateCcw)
        }
        // Stop stays clickable while it waits: it is never held back.
        Resolution::Stop { label } => {
            action(state, label, Command::Machine(MachineCmd::Stop)).with_icon(IconId::Square)
        }
        Resolution::Inspect { label, .. } => {
            action(state, label, Command::Machine(MachineCmd::ReadSwitches)).with_icon(IconId::ScanSearch)
        }
    }
}
