//! The operation inspector's view models (P18), with the Add operation, Probing and NC source
//! dialogs.

use openspindle_app::Command;
use openspindle_ports::{Edit, OperationId, ParamKey, ParamValue, SetupId};

use super::{ActionVm, AlertVm, CodeListingVm, EmptyVm, FieldGroupVm, ItemRowVm, LoadingVm, TileVm};

/// The selected operation's inspector, in place of the setup's: what is wrong with it, then its
/// fields by group (its name, flags and source's editor, its tools), and the work under way.
#[derive(Clone, Debug, PartialEq)]
pub struct OperationInspectorVm {
    /// The panel's title: its name.
    pub title: String,
    pub setup: SetupId,
    pub operation: OperationId,
    pub alerts: Vec<AlertVm>,
    pub groups: Vec<FieldGroupVm>,
    /// "Updating toolpath…" while a PCB operation's program is generated.
    pub updating: Option<LoadingVm>,
}

/// Where a parameter's change goes: the operation it belongs to, at the revision shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParamTarget {
    pub(crate) setup: SetupId,
    pub(crate) operation: OperationId,
    pub(crate) key: ParamKey,
    pub(crate) revision: i64,
}

impl ParamTarget {
    pub(crate) fn command(&self, value: ParamValue) -> Command {
        Command::Edit(Edit::OperationParam {
            setup: self.setup.clone(),
            operation: self.operation.clone(),
            key: self.key.clone(),
            value,
            expected_revision: Some(self.revision),
        })
    }
}

/// A setup's tool table entry `from`, which a committed number moves to (`Edit::ToolRenumber`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolNumberTarget {
    pub(crate) setup: SetupId,
    pub(crate) from: i64,
}

impl ToolNumberTarget {
    pub(crate) fn command(&self, to: f64) -> Command {
        // The field takes whole numbers in the machine's range only.
        let to = to as i64;
        Command::Edit(Edit::ToolRenumber { setup: self.setup.clone(), from: self.from, to })
    }
}

/// The Add operation dialog: its sources, PCB and Probing; choosing Probing shows its strategies
/// in the dialog, with Back.
#[derive(Clone, Debug, PartialEq)]
pub struct AddOperationVm {
    pub title: &'static str,
    /// Opens the PCB importer.
    pub pcb: ItemRowVm,
    /// Shows the Probing step (the dialog keeps it); its choice says why Probing cannot add.
    pub probing: ItemRowVm,
    pub probing_step: ProbingVm,
    /// "Back".
    pub back: &'static str,
    pub close: ActionVm,
}

/// The Probing picker: the strategies Probing offers the setup.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbingVm {
    pub title: &'static str,
    /// "Setup".
    pub legend: &'static str,
    /// Why Probing offers nothing for the setup.
    pub unavailable: Option<String>,
    /// A tile per strategy: its picture, name, what it does and what adding changes. Clicking it
    /// selects it (the dialog keeps the selection); the footer then runs the buttons of the
    /// selected tile's `actions`: "Start Interactive", which starts its flow without adding an
    /// operation, and "Add to Setup", which adds the operation, selects it and closes the dialog.
    /// The tile's choice says whether it can be selected for the setup, and why not.
    pub strategies: Vec<TileVm>,
    pub close: ActionVm,
}

/// The NC source viewer: an operation's NC as the setup's program has it.
#[derive(Clone, Debug, PartialEq)]
pub struct NcSourceVm {
    /// The operation's name.
    pub title: String,
    /// The operation's lines, a header row before each section.
    pub listing: Option<CodeListingVm>,
    /// Why there is no NC to show ("No program").
    pub empty: Option<EmptyVm>,
    pub close: ActionVm,
}
