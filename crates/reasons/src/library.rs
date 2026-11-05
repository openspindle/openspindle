//! Why the tool library, the Models library or the machine profiles refuse a change now.

use serde::{Deserialize, Serialize};

/// Why the tool library, the Models library or the machine profiles refuse a change now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "library", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LibraryReason {
    /// "a.step: …; b.step: …": the models that were not added, each why.
    NotAdded {
        failures: Vec<crate::Reason>,
    },
    /// "The mesh couldn't be set: …"
    MeshNotSet {
        reason: Box<crate::Reason>,
    },
    /// "The part couldn't be set: …"
    PartNotSet {
        reason: Box<crate::Reason>,
    },
    /// "Loading catalogs…"
    LoadingCatalogs,
    /// "Wait for the import or export to finish."
    WaitImportExport,
    /// "Wait for the library to finish loading or importing."
    WaitLibrary,
    /// "Answer the question about unsaved changes first."
    AnswerUnsavedFirst,
    /// "Select a tool."
    SelectTool,
    /// "The library has no tools of its own."
    NoOwnTools,
    /// "Catalog tools and a library's last tool can't be deleted."
    CannotDelete,
    /// "Catalog tools can't be changed."
    CatalogUnchangeable,
    /// "The setup's tool table does not hold this tool: add it to the setup, or give it a number under Post processing, to load it."
    NotInToolTable,
    /// "That isn't the tool being edited."
    NotBeingEdited,
    /// "Catalog tools can't be changed. Copy the tool to My tools first."
    CopyCatalogTool,
    /// "The tool library was not taken in."
    ToolLibraryNotTaken,
    /// "The machine profiles are still loading."
    ProfilesLoading,
    /// "The machine profiles could not be read."
    ProfilesUnread,
    /// "That model is no longer in the Models library."
    ModelNotInLibrary,
    /// "The setup no longer exists."
    SetupGone,
    /// "Choosing models…"
    ChoosingModels,
    AddingModel {
        file: String,
    },
    /// "Read-only. Copy to My Models to edit it."
    ReadOnlyModel,
    /// "This model is your own already."
    OwnModelAlready,
    /// "It is no longer in the model."
    NotInModel,
    /// "Choose a STEP file (.step, .stp)."
    ChooseStep,
    ToolLibraryUnread {
        error: String,
    },
    ToolLibraryUnsaved {
        error: String,
    },
    MaterialsUnread {
        error: String,
    },
    MaterialsUnsaved {
        error: String,
    },
    ProfilesUnreadFor {
        error: String,
    },
    ProfilesUnsaved {
        error: String,
    },
    ModelUnchanged {
        error: String,
    },
    LibraryNotImported {
        error: Option<String>,
    },
    LibraryNotExported {
        error: Option<String>,
    },
}
