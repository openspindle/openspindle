//! What the app is doing now, while a control waits for it.

use serde::{Deserialize, Serialize};

/// What the app is doing now, while a control waits for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "progress", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProgressReason {
    /// "Reading the Models library…"
    ReadingModels,
    /// "Choosing NC programs…"
    ChoosingPrograms,
    /// "Reading NC programs…"
    ReadingPrograms,
    /// "Planning the import…"
    PlanningImport,
    /// "Reading Autodesk Fusion documents…"
    ReadingFusionDocuments,
    /// "Importing library…"
    ImportingLibrary,
    /// "Exporting library…"
    ExportingLibrary,
    Reading {
        name: String,
    },
    ReadingCount {
        count: usize,
    },
    Opening {
        name: String,
    },
    Saving {
        name: String,
    },
    /// "Sending Clamps v64 from Autodesk Fusion…"
    SendingFromFusion {
        name: String,
    },
    Posting {
        name: String,
    },
    PostingSetups {
        count: usize,
    },
}
