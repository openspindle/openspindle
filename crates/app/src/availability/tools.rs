//! The tool library dialog: nothing while a library file is imported or exported, the catalogs
//! awaited where a new tool's id needs them, catalog tools read-only, and unsaved changes
//! answered first.

use openspindle_ports::Availability;
use openspindle_ports::LibraryReason;

use crate::state::StepKind;

use crate::command::ToolsCmd;
use crate::state::{AppState, ToolsView};

pub(crate) const LOADING: LibraryReason = LibraryReason::LoadingCatalogs;
const BUSY: LibraryReason = LibraryReason::WaitImportExport;
const LOCKED: LibraryReason = LibraryReason::WaitLibrary;
const PENDING_FIRST: LibraryReason = LibraryReason::AnswerUnsavedFirst;
const NO_TOOL: LibraryReason = LibraryReason::SelectTool;

/// Whether the edited tool has unsaved changes.
pub(crate) fn dirty(tools: &ToolsView) -> bool {
    tools.dialog.draft.is_some()
}

/// Whether the edited tool is a catalog's, unchanged: read-only.
fn catalog_tool(state: &AppState) -> bool {
    let tools = &state.tools;
    let id = tools.editing_id();
    !dirty(tools) && id.is_some_and(|id| tools.entry(&id).is_some_and(|entry| entry.catalog.is_some()))
}

/// The tool number a flow's Tool Selection needs, while it asks for the tool.
pub(crate) fn needed_number(state: &AppState) -> Option<i64> {
    let flow = state.prepare.flow.as_ref().filter(|flow| flow.step_kind() == Some(StepKind::Tool))?;
    flow.spec.tool.as_ref().map(|tool| tool.number)
}

/// The number the Device page loads the library tool `id` by, as the setup's program changes to
/// it: the one a flow's Tool Selection needs, else the selected setup's tool table entry holding
/// it, else the tool's own post-processor number (its draft's while it is edited).
pub(crate) fn load_number(state: &AppState, id: &str) -> Option<i64> {
    let table = || {
        let plate = state.workspace.outline.selected_setup()?;
        plate.tools.iter().find(|entry| entry.tool.as_deref() == Some(id))?.number
    };
    let own = || {
        let tools = &state.tools;
        let draft = tools.dialog.draft.as_ref().filter(|draft| draft.id == id);
        draft.or_else(|| Some(&tools.entry(id)?.tool))?.post_process.number
    };
    needed_number(state).or_else(table).or_else(own)
}

/// Whether the edited tool can be deleted: a library tool of its own, not its last.
pub(crate) fn deletable(state: &AppState) -> bool {
    let library = &state.workspace.outline.tools;
    let tools = &state.tools;
    tools.editing_id().is_some_and(|id| {
        let unchanged_catalog = tools.entry(&id).is_some_and(|entry| entry.catalog.is_some());
        !unchanged_catalog && library.iter().any(|tool| tool.id == id) && library.len() > 1
    })
}

pub(crate) fn command(state: &AppState, cmd: &ToolsCmd) -> Availability {
    let tools = &state.tools;
    let busy = tools.dialog.busy.is_some();
    let loading = tools.catalogs_loading;
    let pending = tools.dialog.pending.is_some();
    let editing = tools.editing_id();
    let reason = match cmd {
        ToolsCmd::Select(_)
        | ToolsCmd::Sort { .. }
        | ToolsCmd::Close
        | ToolsCmd::Import(_)
        | ToolsCmd::UndoDelete
            if busy =>
        {
            Some(BUSY)
        }
        ToolsCmd::New if busy => Some(BUSY),
        ToolsCmd::New | ToolsCmd::RetryCatalogs if loading => Some(LOADING),
        ToolsCmd::Export(_) if busy => Some(BUSY),
        ToolsCmd::Export(_) if state.workspace.outline.tools.is_empty() => Some(LibraryReason::NoOwnTools),
        ToolsCmd::Duplicate | ToolsCmd::Delete if editing.is_none() => Some(NO_TOOL),
        ToolsCmd::Duplicate | ToolsCmd::Delete if busy => Some(BUSY),
        ToolsCmd::Duplicate | ToolsCmd::Delete if loading => Some(LOCKED),
        ToolsCmd::Delete if !deletable(state) => Some(LibraryReason::CannotDelete),
        ToolsCmd::Save | ToolsCmd::Use if editing.is_none() => Some(NO_TOOL),
        ToolsCmd::Save if catalog_tool(state) => Some(LibraryReason::CatalogUnchangeable),
        ToolsCmd::Save | ToolsCmd::Use if busy => Some(BUSY),
        ToolsCmd::Save if loading => Some(LOADING),
        ToolsCmd::Save | ToolsCmd::Use if pending => Some(PENDING_FIRST),
        ToolsCmd::Use
            if tools.dialog.load && editing.as_deref().and_then(|id| load_number(state, id)).is_none() =>
        {
            Some(LibraryReason::NotInToolTable)
        }
        ToolsCmd::Draft(tool) if editing.as_deref() != Some(tool.id.as_str()) => {
            Some(LibraryReason::NotBeingEdited)
        }
        ToolsCmd::Draft(_) if catalog_tool(state) => Some(LibraryReason::CopyCatalogTool),
        _ => None,
    };
    match reason {
        Some(reason) => Availability::unavailable(reason),
        None => Availability::allowed(),
    }
}
