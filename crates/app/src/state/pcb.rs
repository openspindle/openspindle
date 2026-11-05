//! PCB: files being read into operations, the conversion under way, failed conversions,
//! linked files as they are on disk, and pcb2gcode's status.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use openspindle_ports::host::PcbStatus;
use openspindle_ports::{OperationId, Outline, Reason, SetupId};
use tokio::task::AbortHandle;

/// A linked file as it compares with the copy its operation keeps.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkedFile {
    Checking,
    /// The kept copy is the file's latest.
    Current,
    /// The file changed on disk at this time (ms since the Unix epoch).
    Changed(f64),
    Missing,
    Unreadable(String),
}

/// What a linked file was checked as: the operation, the file's path and the kept copy's hash.
pub type LinkedKey = (OperationId, PathBuf, String);

/// A conversion under way.
#[derive(Clone, Debug)]
pub struct Converting {
    pub setup: SetupId,
    pub operation: OperationId,
    /// The operation's revision it converts.
    pub revision: i64,
    pub(crate) abort: AbortHandle,
}

#[derive(Clone, Debug, Default)]
pub struct PcbView {
    /// Files being read for the PCB dialog.
    pub reading: bool,
    /// Why the PCB dialog's files were not added.
    pub error: Option<Reason>,
    pub converting: Option<Converting>,
    /// Conversions that failed, by operation, with the revision they failed at: they run again
    /// only after the operation changes, or on Retry.
    pub failed: HashMap<OperationId, (i64, Reason)>,
    /// An operation's file being read again (Replace file, Update).
    pub reading_source: Option<OperationId>,
    /// Why the operation's file could not be read again.
    pub source_error: Option<(OperationId, Reason)>,
    /// The selected operation's linked file.
    pub linked: Option<(LinkedKey, LinkedFile)>,
    pub status: Option<PcbStatus>,
    /// Checking or choosing pcb2gcode.
    pub checking: bool,
    /// Why choosing pcb2gcode failed.
    pub settings_error: Option<String>,
    /// The outline the conversions last followed.
    pub(crate) seen: Option<Arc<Outline>>,
}

impl PcbView {
    /// A conversion of the operation at `revision` started; `abort` stops it.
    pub(crate) fn start_converting(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        abort: AbortHandle,
    ) {
        self.converting = Some(Converting { setup: plate, operation, revision, abort });
    }
}
