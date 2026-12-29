//! Why the project, its setups or a pick in them refuse a change now, or what a change did.

use serde::{Deserialize, Serialize};

/// Why the project, its setups or a pick in them refuse a change now, or what a change did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "project", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProjectReason {
    /// "Pick with the project in front."
    PickInFront,
    /// "Pick on the interactive run's Position step."
    PickOnPositionStep,
    /// "Pick what it probes on the interactive run's Choose step."
    PickOnChooseStep,
    /// "Nothing is being picked."
    NothingPicked,
    /// "The setup places nothing."
    SetupPlacesNothing,
    /// "It is no longer on the setup."
    NoLongerOnSetup,
    /// "Click one of the points."
    ClickAPoint,
    /// "It is not placed by a relation."
    NotRelated,
    /// "That constraint is no longer there."
    ConstraintGone,
    /// "Its relation changed."
    RelationChanged,
    /// "That model is no longer there."
    ModelGone,
    /// "It has no point to touch with."
    NoTouchPoint,
    /// "The operation's paths are not ready yet."
    PathsNotReady,
    /// "That path is no longer in the operation's toolpath."
    PathGone,
    /// "Click a corner or vertical edge of the stock or part."
    ClickCornerOrEdge,
    /// "Click an edge of the stock or a fixture."
    ClickEdge,
    /// "The operation does not trace edges."
    NoTracedEdges,
    /// "This model is no longer in the Models library."
    LibraryModelGone,
    /// "The project is being saved."
    Saving,
    /// "A file dialog is open."
    FileDialogOpen,
    /// "That document is not open."
    DocumentNotOpen,
    /// "A project is being opened."
    Opening,
    /// "A model is kept in the Models library as it is changed."
    ModelKept,
    /// "Nothing to undo."
    NothingToUndo,
    /// "Nothing to redo."
    NothingToRedo,
    /// "Newer changes follow this one. Undo them first with Edit › Undo."
    NewerChanges,
    /// "The program has no lines that run."
    NoLinesRun,
    /// "Select a setup first."
    SelectSetupFirst,
    /// "The setup has nothing to machine."
    NothingToMachine,
    /// "The edit failed unexpectedly; nothing changed."
    EditFailed,
    /// "Select a fixture, the stock or the part to move it."
    SelectToMove,
    /// "Finish or stop the job before choosing a file."
    FileDialogDuringJob,
    /// "Add a setup first."
    AddSetupFirst,
    /// "No tool change is waiting."
    NoToolChange,
    Removed {
        name: String,
    },
    Moved {
        name: String,
        to: String,
    },
    Saved {
        name: Option<String>,
    },
    WorkOriginAt {
        x: f64,
        y: f64,
    },
    Unread {
        error: String,
    },
    NewUnread {
        error: String,
    },
    OpenFailed {
        error: String,
    },
    SaveFailed {
        error: String,
    },
    ModelNotShown {
        key: String,
        message: String,
    },
    PreferencesUnread {
        error: String,
    },
    PreferencesUnsaved {
        error: String,
    },
    SettingUnsaved {
        error: String,
    },
}
