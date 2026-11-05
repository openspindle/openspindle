//! Why the tool library, the Models library or the machine profiles refuse a change now, as views say it.

use openspindle_ports::LibraryReason;

/// A library reason as a sentence.
pub(crate) fn library_text(reason: &LibraryReason) -> String {
    match reason {
        LibraryReason::NotAdded { failures } => {
            failures.iter().map(super::reason_words::reason_text).collect::<Vec<_>>().join("; ")
        }
        LibraryReason::PartNotSet { reason } => {
            format!("The part couldn't be set: {}", super::reason_words::reason_text(reason))
        }
        LibraryReason::MeshNotSet { reason } => {
            format!("The mesh couldn't be set: {}", super::reason_words::reason_text(reason))
        }
        LibraryReason::LoadingCatalogs => "Loading catalogs…".to_owned(),
        LibraryReason::WaitImportExport => "Wait for the import or export to finish.".to_owned(),
        LibraryReason::WaitLibrary => "Wait for the library to finish loading or importing.".to_owned(),
        LibraryReason::AnswerUnsavedFirst => "Answer the question about unsaved changes first.".to_owned(),
        LibraryReason::SelectTool => "Select a tool.".to_owned(),
        LibraryReason::NoOwnTools => "The library has no tools of its own.".to_owned(),
        LibraryReason::CannotDelete => "Catalog tools and a library's last tool can't be deleted.".to_owned(),
        LibraryReason::CatalogUnchangeable => "Catalog tools can't be changed.".to_owned(),
        LibraryReason::NotInToolTable => "The setup's tool table does not hold this tool: add it to the setup, or give it a number under Post processing, to load it.".to_owned(),
        LibraryReason::NotBeingEdited => "That isn't the tool being edited.".to_owned(),
        LibraryReason::CopyCatalogTool => "Catalog tools can't be changed. Copy the tool to My tools first.".to_owned(),
        LibraryReason::ToolLibraryNotTaken => "The tool library was not taken in.".to_owned(),
        LibraryReason::ProfilesLoading => "The machine profiles are still loading.".to_owned(),
        LibraryReason::ProfilesUnread => "The machine profiles could not be read.".to_owned(),
        LibraryReason::ModelNotInLibrary => "That model is no longer in the Models library.".to_owned(),
        LibraryReason::SetupGone => "The setup no longer exists.".to_owned(),
        LibraryReason::ChoosingModels => "Choosing models…".to_owned(),
        LibraryReason::AddingModel { file } => format!("Adding {file}…"),
        LibraryReason::ReadOnlyModel => "Read-only. Copy to My Models to edit it.".to_owned(),
        LibraryReason::OwnModelAlready => "This model is your own already.".to_owned(),
        LibraryReason::NotInModel => "It is no longer in the model.".to_owned(),
        LibraryReason::ChooseStep => "Choose a STEP file (.step, .stp).".to_owned(),
            LibraryReason::ToolLibraryUnread { error } => format!("The tool library could not be read: {error}"),
        LibraryReason::ToolLibraryUnsaved { error } => format!("The tool library was not saved: {error}"),
        LibraryReason::MaterialsUnread { error } => format!("The Materials library could not be read: {error}"),
        LibraryReason::MaterialsUnsaved { error } => format!("The Materials library was not saved: {error}"),
        LibraryReason::ProfilesUnreadFor { error } => format!("The machine profiles could not be read: {error}"),
        LibraryReason::ProfilesUnsaved { error } => format!("The machine profiles were not saved: {error}"),
        LibraryReason::ModelUnchanged { error } => format!("The model couldn't be changed: {error}"),
        LibraryReason::LibraryNotImported { error } => error.clone().unwrap_or_else(|| "Could not import this library.".to_owned()),
        LibraryReason::LibraryNotExported { error } => error.clone().unwrap_or_else(|| "Could not export the tool library.".to_owned()),
    }
}
