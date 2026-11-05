//! Interactive flows: a guided sequence of steps the Prepare page runs as its own state, which
//! gathers values step by step and can end in a machine run. What a flow asks is data the engine
//! builds from the domain (`WorkspaceEngine::interactive`); the app runs every flow with one step
//! machine.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{OperationId, OperationParam, ParamKey, ParamValue, SetupId, StrategyPictureKey};
use crate::{ChoiceTarget, StrategyId};

/// Why an engine without interactive runs refuses one.
pub const INTERACTIVE_NOT_AVAILABLE: &str = "Interactive runs are not available.";

/// What a flow is about. More kinds come later (setup flows: fixture placement, stock from probe…).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum FlowSubject {
    /// A probing operation of a setup, run on its own.
    Operation { setup: SetupId, operation: OperationId },
    /// A probing strategy run on a setup from Probing, without adding an operation: the run is
    /// one of the strategy at its defaults for the setup, with the flow's values. `variant` is
    /// the choice it starts on (a corner); None for the strategy's own. `probe` is the library
    /// probe its run takes, in the number the machine needs it in; None for the one a new
    /// operation of the strategy takes.
    Strategy {
        setup: SetupId,
        strategy: StrategyId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant: Option<ChoiceTarget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        probe: Option<String>,
    },
}

impl FlowSubject {
    /// The setup the flow runs on.
    pub fn setup(&self) -> &SetupId {
        match self {
            Self::Operation { setup: plate, .. } | Self::Strategy { setup: plate, .. } => plate,
        }
    }

    /// The setup's operation the flow runs; None for a strategy's run, which has none.
    pub fn operation(&self) -> Option<&OperationId> {
        match self {
            Self::Operation { operation, .. } => Some(operation),
            Self::Strategy { .. } => None,
        }
    }
}

/// One of a flow's choices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlowChoice {
    pub target: ChoiceTarget,
    /// The strategy picture to draw it with, with this choice as its variant.
    pub picture: Option<StrategyPictureKey>,
}

/// The tool a flow's run needs: its setup tool number, the library tool's id and its label (the
/// probe).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlowTool {
    pub number: i64,
    pub id: String,
    pub label: String,
}

/// What a finished run reports, and can be stored under a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowResultKind {
    /// The machine's work offset after the run: the found corner, side or centre.
    WorkOffset,
    /// What an inspection measured (`InspectionReport`), shown as the job's stage shows it.
    Inspection,
    None,
}

/// How a flow's run goes on the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowRunMode {
    /// Its program (`interactive_program`), played as a job.
    #[default]
    Program,
    /// Its touches (`interactive_touches`), each sent on its own as a probe touch, so the
    /// machine reports every contact; it sets no work offset.
    Touches,
}

/// What an interactive run plays as a job: its program, and its operations whose probing reports
/// contacts, in program order (`RunRequest::contacts`).
#[derive(Clone, Debug, PartialEq)]
pub struct InteractiveProgram {
    pub source: Arc<str>,
    pub contacts: Vec<OperationId>,
}

/// A flow's definition for one subject, built by the engine from the domain (strategy, machine definition, tool
/// table). Data only: the app runs every flow with the same step machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractiveSpec {
    /// "Interactive probing".
    pub title: String,
    /// The tool the run needs.
    pub tool: Option<FlowTool>,
    /// What it offers to choose, and the choice preselected from the operation; none for a run
    /// that only touches down where the probe is.
    pub choices: Vec<FlowChoice>,
    pub choice: Option<ChoiceTarget>,
    /// The operation's parameter whose choice values the choice ids are, for writing the chosen
    /// one back to the operation (a strategy's run keeps it in the flow's draft).
    pub choice_key: Option<ParamKey>,
    /// The Parameters step's rows: the operation's own rows for these keys.
    pub parameters: Vec<OperationParam>,
    pub result: FlowResultKind,
    /// How its run goes on the machine.
    #[serde(default)]
    pub run: FlowRunMode,
    /// Override WCS as the operation keeps it: whether the run leaves the machine's work offset
    /// where it finds it; off, it puts the one from before back after. Off for a run that sets
    /// none (an inspection).
    #[serde(default)]
    pub override_wcs: bool,
    /// Why the run always leaves the work offset where it finds it: the method that runs it on the
    /// setup's machine cannot only measure. None where Override WCS can be turned off.
    #[serde(default)]
    pub override_forced: Option<String>,
}

/// The values a flow has gathered: what its run is compiled with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowDraft {
    pub choice: Option<ChoiceTarget>,
    /// Parameter values changed in the flow; the others are the operation's.
    pub values: Vec<(ParamKey, ParamValue)>,
}

impl FlowDraft {
    /// The value changed in the flow for `key`, if it was.
    pub fn value(&self, key: &ParamKey) -> Option<&ParamValue> {
        self.values.iter().find(|(changed, _)| changed == key).map(|(_, value)| value)
    }
}
