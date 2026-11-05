//! The tool numbers a machine's NC selects its tools by (`ToolNumbers`): those its cutting tools
//! take, and those its firmware keeps for tools of its own, its probes among them.

use std::collections::HashSet;
use std::ops::RangeInclusive;

/// A tool number a machine's firmware keeps for a tool of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptNumber {
    pub number: i64,
    /// What it is kept for, as messages name it: "3D probe".
    pub name: &'static str,
    /// Whether a probe fills it: only a probe goes there, and a probe nowhere else.
    pub probe: bool,
}

/// The tool numbers a machine's NC selects its tools by. A machine definition has them
/// (`MachineDefinition::tool_numbers`); a setup's tool table keeps to its machine's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolNumbers {
    /// The numbers its cutting tools take: a tool changer's slots, or any number a manual change
    /// asks for.
    pub tools: RangeInclusive<i64>,
    /// The numbers its firmware keeps for tools of its own, which no cutting tool takes.
    pub kept: &'static [KeptNumber],
}

impl ToolNumbers {
    /// What the firmware keeps `number` for; None for a number it keeps for nothing.
    pub fn kept(&self, number: Option<i64>) -> Option<&KeptNumber> {
        let number = number?;
        self.kept.iter().find(|kept| kept.number == number)
    }

    /// Whether `number` is a probe's.
    pub fn is_probe(&self, number: Option<i64>) -> bool {
        self.kept(number).is_some_and(|kept| kept.probe)
    }

    /// Why a cutting tool cannot take `number`; None when it can.
    pub fn refusal(&self, number: i64) -> Option<String> {
        if let Some(kept) = self.kept(Some(number)) {
            return Some(format!("T{number} is kept for the {}.", kept.name));
        }
        (!self.tools.contains(&number))
            .then(|| format!("Choose a tool number from {} to {}.", self.tools.start(), self.tools.end()))
    }

    /// The lowest number a cutting tool can take that `used` does not hold; None when it holds
    /// them all.
    pub fn lowest_free(&self, used: &HashSet<Option<i64>>) -> Option<i64> {
        self.tools.clone().find(|number| self.refusal(*number).is_none() && !used.contains(&Some(*number)))
    }
}
