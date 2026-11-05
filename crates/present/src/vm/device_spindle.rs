//! The Device Spindle card's view model (P07).

use openspindle_app::{Command, MachineCmd};
use openspindle_ports::MachineCommand;

use super::{ActionVm, HeaderVm, NumberFieldVm, NumberInput, ReadingVm, Submit, SubmitVm};

#[derive(Clone, Debug, PartialEq)]
pub struct SpindleVm {
    /// "Spindle".
    pub header: HeaderVm,
    /// "Target Speed", rpm, whole, within the machine's range.
    pub target: NumberFieldVm,
    /// "Set Speed" (Play): the speed typed, refused while the field is empty.
    pub start: SubmitVm<SpindleStart>,
    /// "Stop".
    pub stop: ActionVm,
    /// "Actual Speed", rpm; empty while unknown.
    pub actual: ReadingVm,
}

/// Set Speed: the spindle at the speed typed, and at no other: with the field empty there is no
/// speed to start at, so it is refused.
#[derive(Clone, Debug, PartialEq)]
pub struct SpindleStart;

impl Submit for SpindleStart {
    type Input = NumberInput;

    fn refusal(&self, typed: &NumberInput) -> Option<String> {
        match typed {
            Err(reason) => Some(reason.clone()),
            Ok(None) => Some("Enter a speed.".to_owned()),
            Ok(Some(rpm)) if *rpm <= 0.0 => Some("Enter a speed above 0 rpm.".to_owned()),
            Ok(Some(_)) => None,
        }
    }

    fn command(&self, typed: &NumberInput) -> Option<Command> {
        let rpm = typed.as_ref().ok().copied().flatten().filter(|rpm| *rpm > 0.0)?;
        Some(Command::Machine(MachineCmd::Command(MachineCommand::SpindleStart { rpm: rpm.round() })))
    }
}
