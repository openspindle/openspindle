//! Why a PCB operation, its files or pcb2gcode refuse a change now, as views say it.

use openspindle_ports::PcbReason;

/// A pcb reason as a sentence.
pub(crate) fn pcb_text(reason: &PcbReason) -> String {
    match reason {
        PcbReason::JobActive => "PCB editing is unavailable while running a job.".to_owned(),
        PcbReason::FileBeingRead => "The file is being read.".to_owned(),
        PcbReason::ReadingFiles => "Reading the files…".to_owned(),
        PcbReason::ReadingFile => "Reading the file…".to_owned(),
        PcbReason::AFileBeingRead => "A file is being read.".to_owned(),
        PcbReason::CheckingPcb2gcode => "Checking pcb2gcode…".to_owned(),
        PcbReason::OperationGone => "This PCB operation is no longer available.".to_owned(),
        PcbReason::NotLinked => "This operation's file is not linked to a file on disk.".to_owned(),
        PcbReason::ExactlyOne => "This source must produce exactly one operation.".to_owned(),
        PcbReason::SelectOperation => "Select a PCB operation.".to_owned(),
        PcbReason::UpdateCancelled => "The update was cancelled.".to_owned(),
        PcbReason::KicadPlot { name, problem } => format!("KiCad could not plot {name}: {problem}"),
        PcbReason::TooLargeSource { name } => format!("{name} exceeds the 8 MiB source limit."),
        PcbReason::TooLargeToKeep { name } => format!("{name} is too large to keep in an operation."),
        PcbReason::NoSupportedFiles => {
            "No supported PCB files found. Choose copper, solder mask, outline or drill files.".to_owned()
        }
        PcbReason::TooManyFiles { most } => format!("Import at most {most} PCB files at once."),
        PcbReason::ChangedSinceRead => "This operation changed since it was read.".to_owned(),
        PcbReason::AssignStock => {
            "Assign stock to this setup in the workspace before generating this operation.".to_owned()
        }
        PcbReason::ChooseOperation => "Choose an operation before generating its toolpath.".to_owned(),
        PcbReason::NotAValidValue => "That isn't a valid value.".to_owned(),
        PcbReason::NotASetting => "That isn't a setting of this operation.".to_owned(),
        PcbReason::ToolGone => "The selected tool is no longer in the library. Choose it again.".to_owned(),
        PcbReason::ToolChanged => {
            "This tool or preset has changed. Choose it again from the library.".to_owned()
        }
        PcbReason::FileCannotMake => "This file cannot make that operation.".to_owned(),
        PcbReason::ChooseGerberOrDrill => "Choose a Gerber or drill file.".to_owned(),
        PcbReason::SourceTooLarge => "Choose a source file smaller than 8 MiB.".to_owned(),
    }
}
