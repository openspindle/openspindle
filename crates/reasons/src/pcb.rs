//! Why a PCB operation, its files or pcb2gcode refuse a change now.

use serde::{Deserialize, Serialize};

/// Why a PCB operation, its files or pcb2gcode refuse a change now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "pcb", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PcbReason {
    /// "PCB editing is unavailable while running a job."
    JobActive,
    /// "The file is being read."
    FileBeingRead,
    /// "Reading the files…"
    ReadingFiles,
    /// "Reading the file…"
    ReadingFile,
    /// "A file is being read."
    AFileBeingRead,
    /// "Checking pcb2gcode…"
    CheckingPcb2gcode,
    /// "This PCB operation is no longer available."
    OperationGone,
    /// "This operation's file is not linked to a file on disk."
    NotLinked,
    /// "This source must produce exactly one operation."
    ExactlyOne,
    /// "Select a PCB operation."
    SelectOperation,
    /// "The update was cancelled."
    UpdateCancelled,
    KicadPlot {
        name: String,
        problem: String,
    },
    TooLargeSource {
        name: String,
    },
    TooLargeToKeep {
        name: String,
    },
    /// "No supported PCB files found. Choose copper, solder mask, outline or drill files."
    NoSupportedFiles,
    TooManyFiles {
        most: usize,
    },
    /// "This operation changed since it was read."
    ChangedSinceRead,
    /// "Assign stock to this setup in the workspace before generating this operation."
    AssignStock,
    /// "Choose an operation before generating its toolpath."
    ChooseOperation,
    /// "That isn't a valid value."
    NotAValidValue,
    /// "That isn't a setting of this operation."
    NotASetting,
    /// "The selected tool is no longer in the library. Choose it again."
    ToolGone,
    /// "This tool or preset has changed. Choose it again from the library."
    ToolChanged,
    /// "This file cannot make that operation."
    FileCannotMake,
    /// "Choose a Gerber or drill file."
    ChooseGerberOrDrill,
    /// "Choose a source file smaller than 8 MiB."
    SourceTooLarge,
}
