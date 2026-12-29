//! An interactive flow's view models (I3): the bar across the top of the Prepare view, and the
//! step panel at its bottom right, whose steps reuse the Device cards, the strategy pictures and
//! the operation's parameter rows.

use openspindle_app::{Command, FlowCmd};
use openspindle_ports::ParamValue;

use super::{
    ActionVm, AlertVm, CoordinatesVm, FieldGroupVm, FieldVm, HeaderVm, JogVm, LoadingVm, NumberFieldVm,
    NumberInput, ReadingVm, Submit, SubmitVm, TileVm, ToolSelectionVm, XyzRowVm,
};

/// A flow while it lasts.
#[derive(Clone, Debug)]
pub struct FlowVm {
    /// The flow's own: what the panel's fields are salted with, so a new flow starts afresh.
    pub id: u64,
    pub bar: FlowBarVm,
    pub panel: FlowPanelVm,
}

/// The bar across the top of the view.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowBarVm {
    /// The flow's title ("Straightness Probing") and its step ("Step 2 of 5") after it.
    pub header: HeaderVm,
    /// Cancel, or Stop (the shell's) while the run is going.
    pub end: ActionVm,
    /// Whether `end` is Stop.
    pub stop: bool,
}

/// The step panel: the step's contents, then Back and Next at its foot.
#[derive(Clone, Debug)]
pub struct FlowPanelVm {
    /// The step's title ("Select Probe", "Move Probe").
    pub title: String,
    /// What the step asks of the user, under its title: on Move Probe, where the routine expects
    /// the probe; None for a step that needs none.
    pub description: Option<&'static str>,
    pub step: FlowStepVm,
    /// "Back"; None on the first step and once the run has started.
    pub back: Option<ActionVm>,
    /// "Next"; "Run" on the Run step; "Done" once the run has ended. None while it runs.
    pub next: Option<ActionVm>,
}

/// What a step shows.
#[derive(Clone, Debug)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum FlowStepVm {
    /// The Device Tool card, on the tool the run needs.
    Tool(ToolSelectionVm),
    /// The tiles, one of which is chosen, and what the operation probes, which the 3D view picks:
    /// "Probes  Stock · front-left corner", explained on its label, with Pick at its end.
    Choose {
        tiles: Vec<TileVm>,
        datum: Option<FieldVm>,
    },
    /// The Device Coordinates and Jog cards, Jog's Go to ending with Pick; and the confirm a
    /// picked point opens.
    Position {
        /// Where the probe goes before the run: the operation's start ("Start"), in the program's
        /// work coordinates; None for a strategy's run, which starts where the probe is.
        start: Option<ReadingVm>,
        coordinates: CoordinatesVm,
        jog: JogVm,
        picked: Option<PickedVm>,
    },
    /// The flow's parameter rows, each a number field.
    Parameters(Vec<FieldVm>),
    Run(FlowRunVm),
}

/// The confirm a point picked in the 3D view opens: move over it, or down to a height above it.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedVm {
    /// "Move to the picked point".
    pub title: &'static str,
    /// Where it is, in the Position card's frames: "Work" (from the machine's work offset) and
    /// "Machine"; none without its machine position.
    pub rows: Vec<XyzRowVm>,
    /// "Z Above the Point", what it is, and the height it starts at: what Move XYZ stops at, at
    /// least the least the app takes.
    pub height: NumberFieldVm,
    /// "Move XY": over the point, at the clearance height.
    pub move_xy: ActionVm,
    /// "Move XYZ": over it, then down to the height typed above it.
    pub move_xyz: SubmitVm<MoveToPicked>,
    /// "Cancel": drops the point without moving.
    pub cancel: ActionVm,
}

/// Move XYZ: over the picked point, then down to the height typed above it (the height field's
/// value).
#[derive(Clone, Debug, PartialEq)]
pub struct MoveToPicked;

impl Submit for MoveToPicked {
    type Input = NumberInput;

    fn refusal(&self, height: &NumberInput) -> Option<String> {
        height.as_ref().err().cloned()
    }

    fn command(&self, height: &NumberInput) -> Option<Command> {
        let height = height.clone().ok().flatten()?;
        Some(Command::Flow(FlowCmd::GoToPicked { z_offset: Some(height) }))
    }
}

/// A number field's committed value as a parameter's: rounded for an `integer` one, unset when
/// an `optional` one is emptied; None for an emptied one that is not optional.
pub(crate) fn param_value(value: Option<f64>, integer: bool, optional: bool) -> Option<ParamValue> {
    match (value, integer) {
        (Some(value), true) => Some(ParamValue::Integer(value.round() as i64)),
        (Some(value), false) => Some(ParamValue::Number(value)),
        (None, _) if optional => Some(ParamValue::Unset),
        (None, _) => None,
    }
}

/// The Run step: what will run, the name to store the result under and whether the run leaves the
/// machine's work offset where it finds it; after the run, what it found.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowRunVm {
    /// The tool, the choice, then the parameters, each a label and its value.
    pub summary: Vec<ReadingVm>,
    /// "Save Position as": what the found position is stored as (empty for none); and "Override
    /// WCS" (a checkbox): on, the run leaves the machine's work offset where it finds it; ticked
    /// and disabled where its method cannot only measure. Explained by what it does, or why it
    /// cannot be turned off. None for a run that sets none (an inspection).
    pub fields: FieldGroupVm,
    /// While the program is made and run, and the work offset put back ("Preparing…",
    /// "Running…").
    pub progress: Option<LoadingVm>,
    pub outcome: Option<FlowOutcomeVm>,
}

/// How the run ended: what it found, or why it failed.
#[derive(Clone, Debug, PartialEq)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum FlowOutcomeVm {
    /// What it found ("Front Left Corner Found"), with Pass or Fail within its tolerance for an
    /// inspection, then its X, Y and Z ("-100.000") in machine coordinates ("MCS") and work
    /// coordinates ("WCS"); and what became of the work offset (G54): set here, kept as before, or
    /// why it could not be put back.
    Found {
        header: Box<HeaderVm>,
        coordinates: Vec<XyzRowVm>,
        restored: Option<Result<String, String>>,
        /// What an inspection measured (`inspection_rows`).
        rows: Vec<ReadingVm>,
    },
    Failed(Box<AlertVm>),
}
