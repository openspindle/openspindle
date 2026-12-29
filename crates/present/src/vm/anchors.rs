//! The anchors' view models (P11): the Device Anchors card with its editing form and the write
//! confirmation, and the Job page's Save as anchor with its dialog.

use openspindle_app::{Command, DeviceCmd};
use openspindle_ports::Axis;
use openspindle_ports::composition::{ModelEdit, NodePath};

use super::{
    ActionVm, AlertVm, AxesFieldVm, FieldGroupVm, HeaderVm, ReadingVm, SelectFieldVm, TableVm, ToggleVm,
    model_edit,
};

/// The Device page's Anchors card.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorsVm {
    /// "Anchors", "Reading…" or "Writing…" after it while one is under way, and at its end Edit
    /// (changing the machine positions; none when the machine stores none or none are read),
    /// Probe Anchor (adds a setup probing an anchor's corner, and opens the Job tab) and Read
    /// Anchors (its label saying when it waits for the program; pending while a read is under
    /// way; none when the machine stores none).
    pub header: HeaderVm,
    /// The anchors at their machine X and Y, in the machine's order; none when none are read.
    pub table: Option<TableVm>,
    /// The machine positions being edited, while Edit is open.
    pub form: Option<AnchorFormVm>,
    /// While the connected machine's setups are on a machine model that comes with the app, which
    /// reads leave as it is: that it is, with Copy to My Models.
    pub notice: Option<AlertVm>,
    /// "Bed Offset": where the machine model's bed sits from where its machine definition places it, X and Y, mm;
    /// None unless the connected machine's setups are on a machine model of the user's own.
    pub bed_offset: Option<AxesFieldVm>,
    /// The anchors the user added to that machine model; None without it.
    pub added: Option<AddedAnchorsVm>,
    /// Why the last read failed.
    pub error: Option<String>,
}

/// The machine positions to write.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorFormVm {
    /// Each anchor's fields; disabled while a write is under way.
    pub anchors: Vec<AnchorFieldsVm>,
    pub cancel: ActionVm,
    /// "Write Anchors" ("Writing…"): opens the confirmation with what changes.
    pub write: ActionVm,
}

/// One anchor's machine X and Y fields, and taking where the machine is.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorFieldsVm {
    pub id: String,
    /// "Anchor 1", explained ("Machine coordinates, as the device stores them."): X and Y, mm.
    pub position: AxesFieldVm,
    /// "Use Position".
    pub locate: ActionVm,
}

/// Where one axis of an anchor's machine position being edited goes: its draft, with the other
/// as it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnchorDraftTarget {
    pub(crate) id: String,
    pub(crate) position: [f64; 2],
    pub(crate) index: usize,
}

impl AnchorDraftTarget {
    pub(crate) fn command(&self, value: f64) -> Command {
        let mut position = self.position;
        if let Some(slot) = position.get_mut(self.index) {
            *slot = value;
        }
        Command::Device(DeviceCmd::AnchorDraft { id: self.id.clone(), position })
    }
}

/// The anchors the user added to the machine model, points of its table, as X and Y from its
/// first anchor.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedAnchorsVm {
    /// "Added Anchors", explained, with "Add Anchor" at its end.
    pub legend: FieldGroupVm,
    /// A row each: its name, X and Y from the first anchor (mm); Use Position and Remove at its
    /// end while hovered.
    pub table: TableVm,
}

/// Where one axis of the machine model's bed offset goes: the bed's offset in its parent (`bed`
/// of `model`), from where its machine definition's machine model has it (`origin`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BedOffsetTarget {
    pub(crate) model: String,
    pub(crate) bed: NodePath,
    pub(crate) origin: [f64; 3],
    pub(crate) axis: Axis,
}

impl BedOffsetTarget {
    pub(crate) fn commands(&self, value: f64) -> Vec<Command> {
        let at = self.origin[self.axis.index()] + value;
        vec![model_edit(
            &self.model,
            ModelEdit::Offset { node: self.bed.clone(), axis: self.axis, value: at },
        )]
    }
}

/// "Write Anchors": what changes, then Write Anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteAnchorsVm {
    pub title: &'static str,
    /// "Anchor", "Machine".
    pub columns: [&'static str; 2],
    /// Each coordinate it changes: "Anchor 1 X", "-192.400 mm → -190.000 mm".
    pub changes: Vec<ReadingVm>,
    pub cancel: ActionVm,
    pub write: ActionVm,
}

/// Save as anchor on the Job page, after a 3D probing found its corner or centre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaveAnchorVm {
    /// Opens the dialog; None when there is nothing to save or the machine stores no anchors.
    pub action: Option<ActionVm>,
}

/// "Save as Anchor".
#[derive(Clone, Debug, PartialEq)]
pub struct SaveAsAnchorVm {
    pub title: &'static str,
    /// "Anchor": the anchors it can keep the position as, the chosen one selected.
    pub anchor: SelectFieldVm,
    /// "Move Anchor 2" (a checkbox), explained by what the machine's machine definition says about it,
    /// for the first anchor when it has others.
    pub follow: Option<ToggleVm>,
    /// "Anchor", "Machine".
    pub columns: [&'static str; 2],
    /// Each coordinate it changes: "Anchor 1 X", "-192.400 → -190.000".
    pub changes: Vec<ReadingVm>,
    pub cancel: ActionVm,
    /// "Write Anchors" ("Writing…").
    pub save: ActionVm,
}
