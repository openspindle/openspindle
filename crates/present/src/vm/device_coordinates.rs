//! The Device Position card's view models (P02), and the Set work offset dialog's.

use openspindle_app::{Command, MachineCmd};
use openspindle_ports::{Axis, MachineCommand};

use super::{ActionVm, HeaderVm, NumberFieldVm, NumberInput, ReadoutVm, Submit, SubmitVm, XyzVm};

#[derive(Clone, Debug, PartialEq)]
pub struct CoordinatesVm {
    /// "Position", with "Set Work Offset…" (opens the Set Work Offset dialog) and "Zero XYZ"
    /// (opens the question before zeroing, never zeroes itself) at its end.
    pub header: HeaderVm,
    pub axes: Vec<AxisVm>,
}

/// One axis tile: the work position, with the machine position and the work origin; a click
/// opens zeroing it, or setting where the tool is.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisVm {
    pub axis: Axis,
    /// "Work X", the tile's and the popover field's name.
    pub label: String,
    /// What setting the work position does.
    pub hint: &'static str,
    /// The work position led by its axis, "Machine" and "Work Offset" under it.
    pub readout: ReadoutVm,
    /// "Zero X".
    pub zero: ActionVm,
    /// "Set work X": needs where the tool is.
    pub touch_off: TouchOffVm,
}

/// Sets where the tool is on an axis, in work coordinates: the position typed ("Set work X",
/// mm, its placeholder the current work position) and Set.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchOffVm {
    pub field: NumberFieldVm,
    /// "Set": the position typed, once one is.
    pub set: SubmitVm<TouchOff>,
}

/// Set work: the axis' work position, where the tool is.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchOff {
    axis: Axis,
}

impl TouchOff {
    pub(crate) fn new(axis: Axis) -> Self {
        Self { axis }
    }
}

impl Submit for TouchOff {
    type Input = NumberInput;

    fn refusal(&self, typed: &NumberInput) -> Option<String> {
        typed.as_ref().err().cloned()
    }

    fn command(&self, typed: &NumberInput) -> Option<Command> {
        let position = typed.clone().ok().flatten()?;
        Some(Command::Machine(MachineCmd::Command(MachineCommand::TouchOff { axis: self.axis, position })))
    }
}

/// The Set work offset dialog: machine X and Y, Cancel and Set work offset. The X and Y entered
/// stay in the dialog until it closes.
#[derive(Clone, Debug, PartialEq)]
pub struct SetWorkOffsetVm {
    /// "Set Work Offset".
    pub title: &'static str,
    /// What the entries open with: the anchor or position it was opened at, else the machine's
    /// work offset.
    pub entries: Option<XyzVm>,
    /// "Machine X" and "Machine Y", explained by their hints, mm.
    pub x: NumberFieldVm,
    pub y: NumberFieldVm,
    /// "Set Work Offset": machine X and Y as typed, once both are numbers.
    pub set: SubmitVm<SetWorkOffset>,
    pub cancel: ActionVm,
}

/// Set work offset: the work origin at machine X and Y as typed.
#[derive(Clone, Debug, PartialEq)]
pub struct SetWorkOffset;

impl Submit for SetWorkOffset {
    /// Machine X and Y, as the fields take them.
    type Input = [NumberInput; 2];

    fn refusal(&self, [x, y]: &[NumberInput; 2]) -> Option<String> {
        x.as_ref().err().or(y.as_ref().err()).cloned()
    }

    fn command(&self, [x, y]: &[NumberInput; 2]) -> Option<Command> {
        let (Ok(Some(x)), Ok(Some(y))) = (x, y) else { return None };
        Some(Command::Machine(MachineCmd::Command(MachineCommand::SetWorkOffset { x: *x, y: *y, z: None })))
    }
}
