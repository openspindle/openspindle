//! The tool library: the packaged catalogs, the list's tools, and the dialog's own state.

use std::sync::Arc;

use openspindle_ports::host::{LibraryEntry, ToolCatalog};
use openspindle_ports::{Reason, SetupId, Tool, WorkspaceDoc};

use crate::command::{ToolColumn, ToolScope, ToolTab, ToolsCmd};
use crate::history::StepId;

#[derive(Clone, Debug, Default)]
pub struct ToolsView {
    /// The packaged catalogs read so far.
    pub catalogs: Arc<[ToolCatalog]>,
    /// The catalogs are being read.
    pub catalogs_loading: bool,
    /// Why some catalogs could not be read.
    pub catalogs_error: Option<String>,
    /// The project's library and the catalogs' tools together, each with its catalog when
    /// unchanged; rebuilt off the UI thread when either changes.
    pub entries: Arc<[LibraryEntry]>,
    /// Rises with every change to `entries`, for memoising readers (present's list).
    pub revision: u64,
    pub dialog: ToolDialog,
    /// The stored library has been read: library changes are saved from then on.
    pub loaded: bool,
    /// The library the entries were merged from, and the last saved or hydrated one.
    pub(crate) merged_from: Option<(Vec<Tool>, Option<String>)>,
    pub(crate) merge_generation: u64,
    pub(crate) stored: Option<(Vec<Tool>, Option<String>)>,
    /// The document as opened or saved when the library last looked at it: a new one means the
    /// project was replaced.
    pub(crate) seen_saved: Option<WorkspaceDoc>,
}

/// What the tool library dialog shows and the tool it edits.
#[derive(Clone, Debug, Default)]
pub struct ToolDialog {
    /// The tool open in the editor, by id; None for the one the dialog opens on.
    pub selected: Option<String>,
    /// The editor's values while they differ from the tool's; None for the tool as it is.
    pub draft: Option<Tool>,
    pub tab: ToolTab,
    pub search: String,
    /// The type shown, its kind compared loosely; None for every type.
    pub kind: Option<String>,
    /// The shank shown ("3.175"); None for every shank.
    pub shank: Option<String>,
    pub scope: ToolScope,
    pub sort: (ToolColumn, bool),
    /// The setup's tool number the dialog chooses a tool for.
    pub assign: Option<(SetupId, Option<i64>)>,
    /// The dialog chooses the tool to load in the spindle: Use makes it the Device Tool card's.
    pub load: bool,
    /// What waits on the unsaved-changes prompt.
    pub pending: Option<ToolsCmd>,
    /// The latest outcome, shown in the footer.
    pub status: Option<ToolStatus>,
    /// Import or export failures.
    pub errors: Vec<Reason>,
    /// Warnings from the latest import.
    pub import_notes: Vec<String>,
    /// The history step the latest deletion made, while Undo delete can undo it.
    pub deleted: Option<StepId>,
    /// An import or export is under way ("Importing library…").
    pub busy: Option<Reason>,
}

/// What the tool library dialog did last, which its footer says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Saved,
    /// A library file read: how many tools it added, and how many were already in the library.
    Imported {
        added: usize,
        skipped: usize,
    },
    /// The library written to a file.
    Exported,
    ExportCanceled,
}

impl ToolsView {
    /// The entry of `id`.
    pub fn entry(&self, id: &str) -> Option<&LibraryEntry> {
        self.entries.iter().find(|entry| entry.tool.id == id)
    }

    /// The tool the dialog edits: the one chosen; none until one is.
    pub fn editing_id(&self) -> Option<String> {
        self.dialog.selected.clone()
    }

    /// The catalog's name of `id`.
    pub fn catalog_name(&self, id: &str) -> Option<&str> {
        self.catalogs.iter().find(|catalog| catalog.id == id).map(|catalog| catalog.name.as_str())
    }
}
