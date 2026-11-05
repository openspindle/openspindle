//! NC files read as programs to import. A file is its name and bytes, as a dropped or chosen one
//! comes.

use std::sync::Arc;

use openspindle_domain::import::context::ImportContext;
use openspindle_domain::import::files::FileProblem;
use openspindle_domain::import::plan::{ImportPlan, NEW_SETUP, ProgramText, plan_programs};
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::setup::setup::Setup;
use openspindle_rules::RuleSettings;

use super::fusion::markers::sidecar_markers;
use super::program::import_program;
use super::reader::Reader;
use crate::platform::files::{FILE_KINDS, FileKind, validate_opened_file};

/// A dropped or chosen NC file's text, read as the host reads a file it opens: a size check, a
/// strict UTF-8 decode (a leading byte order mark dropped, as `TextDecoder` drops it), then the
/// program kind's own name and content checks, with the host's messages.
pub fn read_program_text(file_name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > FILE_KINDS.program.max_bytes {
        return Err(format!("{file_name} exceeds the file size limit."));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{file_name} is not valid UTF-8 text."))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    validate_opened_file(FileKind::Program, file_name, text).map(|file| file.contents)
}

/// An NC program as a setup; everything a setup must satisfy is checked before it is used.
pub fn program_setup(name: &str, text: &str, context: &ImportContext) -> Result<Setup, String> {
    let plate = import_program(name, text, context)?;
    plate.validate().map_err(|invalid| invalid.0)?;
    Ok(plate)
}

/// The markers of a sidecar text, as a program keeps them (`sidecar_markers`, `ProgramText::markers`).
pub fn program_markers(sidecar: Option<&str>) -> Option<Arc<str>> {
    sidecar.and_then(sidecar_markers).map(Arc::from)
}

/// A dropped or chosen file to import: its name and bytes, and the sidecar OpenSpindle's Fusion
/// post wrote for it, when one was found beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramFile {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sidecar: Option<Arc<str>>,
}

/// Reads files and plans importing them (`plan_programs`, into a new setup), each with the
/// markers of its sidecar (`program_markers`); a file that cannot be read is reported.
pub fn plan_import(
    files: &[ProgramFile],
    context: &ImportContext,
    kit: &MachineDefinition,
    settings: &RuleSettings,
) -> ImportPlan {
    let mut texts = Vec::new();
    let mut unread = Vec::new();
    for ProgramFile { name: file_name, bytes, sidecar } in files {
        match read_program_text(file_name, bytes) {
            Ok(text) => texts.push(ProgramText {
                file_name: file_name.clone(),
                text,
                origin: None,
                markers: program_markers(sidecar.as_deref()),
            }),
            Err(message) => unread.push(FileProblem { file_name: file_name.clone(), message }),
        }
    }
    let mut plan = plan_programs(&Reader, texts, context, kit, settings, NEW_SETUP);
    unread.append(&mut plan.problems);
    plan.problems = unread;
    plan
}
