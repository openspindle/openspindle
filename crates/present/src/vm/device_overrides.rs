//! The Device Overrides card's view models (P07).

use openspindle_app::{Command, MachineCmd};
use openspindle_ports::MachineCommand;

use super::{HeaderVm, NumberFieldVm, NumberInput, Submit, SubmitVm};

#[derive(Clone, Debug, PartialEq)]
pub struct OverridesVm {
    /// "Overrides".
    pub header: HeaderVm,
    pub feed: OverrideVm,
    pub spindle: OverrideVm,
}

/// An override: the percent typed ("%", whole, within the machine's range; its placeholder the
/// reported percent) and Apply.
#[derive(Clone, Debug, PartialEq)]
pub struct OverrideVm {
    /// "Feed Override" / "Spindle Override", keyed "feed" / "spindle".
    pub field: NumberFieldVm,
    /// "Apply" ("Apply Feed Override"): the percent typed, refused while the field is empty.
    pub apply: SubmitVm<OverrideApply>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverrideKind {
    Feed,
    Spindle,
}

/// Apply: sets the override to the percent typed.
#[derive(Clone, Debug, PartialEq)]
pub struct OverrideApply {
    kind: OverrideKind,
}

impl OverrideApply {
    pub(crate) fn new(kind: OverrideKind) -> Self {
        Self { kind }
    }
}

impl Submit for OverrideApply {
    type Input = NumberInput;

    fn refusal(&self, typed: &NumberInput) -> Option<String> {
        match typed {
            Err(reason) => Some(reason.clone()),
            Ok(None) => Some("Enter a percent.".to_owned()),
            Ok(Some(_)) => None,
        }
    }

    fn command(&self, typed: &NumberInput) -> Option<Command> {
        let percent = typed.as_ref().ok().copied().flatten()?.max(0.0).round();
        Some(Command::Machine(MachineCmd::Command(match self.kind {
            OverrideKind::Feed => MachineCommand::FeedOverride { percent },
            OverrideKind::Spindle => MachineCommand::SpindleOverride { percent },
        })))
    }
}
