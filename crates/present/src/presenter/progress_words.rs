//! What the app is doing now, while a control waits for it, as views say it.

use openspindle_ports::ProgressReason;

/// A progress reason as a sentence.
pub(crate) fn progress_text(reason: &ProgressReason) -> String {
    match reason {
        ProgressReason::ReadingModels => "Reading the Models library…".to_owned(),
        ProgressReason::ChoosingPrograms => "Choosing NC programs…".to_owned(),
        ProgressReason::ReadingPrograms => "Reading NC programs…".to_owned(),
        ProgressReason::PlanningImport => "Planning the import…".to_owned(),
        ProgressReason::ReadingFusionDocuments => "Reading Autodesk Fusion documents…".to_owned(),
        ProgressReason::ImportingLibrary => "Importing library…".to_owned(),
        ProgressReason::ExportingLibrary => "Exporting library…".to_owned(),
        ProgressReason::Reading { name } => format!("Reading {name}…"),
        ProgressReason::ReadingCount { count } => format!("Reading {count} NC programs…"),
        ProgressReason::Opening { name } => format!("Opening {name}…"),
        ProgressReason::Saving { name } => format!("Saving {name}…"),
        ProgressReason::SendingFromFusion { name } => format!("Sending {name} from Autodesk Fusion…"),
        ProgressReason::Posting { name } => format!("Posting {name} from Autodesk Fusion…"),
        ProgressReason::PostingSetups { count } => format!("Posting {count} setups from Autodesk Fusion…"),
    }
}
