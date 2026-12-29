//! The tool numbers a machine definition's machine selects its tools by (the domain's `ToolNumbers`), as
//! `MachineDefinitionOutline::tool_numbers` has them.

use serde::{Deserialize, Serialize};

/// A tool number a machine's firmware keeps for a tool of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeptNumberOutline {
    pub number: i64,
    /// What it is kept for: "3D probe".
    pub name: String,
    /// Whether a probe fills it.
    pub probe: bool,
    /// Why a cutting tool cannot take it, as the domain says.
    pub refusal: String,
}

/// The numbers its cutting tools take, from `first` to `last`, and those its firmware keeps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolNumbersOutline {
    pub first: i64,
    pub last: i64,
    /// Why a number outside them is refused, as the domain says.
    pub out_of_range: String,
    pub kept: Vec<KeptNumberOutline>,
}

impl ToolNumbersOutline {
    /// What the firmware keeps `number` for; None for a number it keeps for nothing.
    pub fn kept(&self, number: Option<i64>) -> Option<&KeptNumberOutline> {
        let number = number?;
        self.kept.iter().find(|kept| kept.number == number)
    }

    /// Why a cutting tool cannot take `number`; None when it can.
    pub fn refusal(&self, number: i64) -> Option<&str> {
        if let Some(kept) = self.kept(Some(number)) {
            return Some(&kept.refusal);
        }
        (!(self.first..=self.last).contains(&number)).then_some(self.out_of_range.as_str())
    }
}
