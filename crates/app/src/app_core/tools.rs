//! The tool library: the stored library (read at start, written after each change), the packaged
//! catalogs merged with the project's library for the list, and the dialog's commands. Library
//! changes are `Edit::LibraryTools` and `Edit::ToolAssign`; Set and Change tool are machine
//! commands, never these.

use openspindle_ports::host::{FileFilter, LibraryEntry, Loaded, ToolCatalogs, ToolImport, ToolLibrary};
use openspindle_ports::{HostError, LibraryReason, ProgressReason, ProjectReason, Tool, ToolKind};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::availability::tools::{command as tools_command, dirty, load_number, needed_number};
use crate::command::{ToolScope, ToolsCmd, ToolsPendingChoice};
use crate::state::ToolStatus;

/// The extensions a tool library file opens with, and the one Export writes.
const LIBRARY_EXTENSIONS: &[&str] = &["zip", "json", "tools"];
const EXPORT_EXTENSION: &str = "json";

impl Core {
    pub(super) fn tools(&mut self, cmd: ToolsCmd) {
        match cmd {
            ToolsCmd::Assign { setup: plate, number } => self.assign_tool(plate, number),
            ToolsCmd::Load => self.load_tool(),
            ToolsCmd::Select(_)
            | ToolsCmd::New
            | ToolsCmd::Duplicate
            | ToolsCmd::Delete
            | ToolsCmd::Close
            | ToolsCmd::Import(_)
            | ToolsCmd::Export(_) => self.guard_tools(cmd),
            ToolsCmd::Tab(tab) => self.state.tools.dialog.tab = tab,
            ToolsCmd::Search(text) => {
                self.state.tools.dialog.search = text;
            }
            ToolsCmd::Kind(kind) => {
                self.state.tools.dialog.kind = kind;
            }
            ToolsCmd::Shank(shank) => {
                self.state.tools.dialog.shank = shank;
            }
            ToolsCmd::Catalog(scope) => {
                self.state.tools.dialog.scope = scope;
            }
            ToolsCmd::Sort { column, descending } => {
                self.state.tools.dialog.sort = (column, descending);
            }
            ToolsCmd::Draft(tool) => self.draft_tool(*tool),
            ToolsCmd::UndoDelete => self.undo_delete_tool(),
            ToolsCmd::Save => {
                self.save_tool();
            }
            ToolsCmd::Use => self.use_tool(),
            ToolsCmd::Pending(choice) => self.answer_tools_pending(choice),
            ToolsCmd::RetryCatalogs => self.load_catalogs(),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Loading, merging and saving

    /// Reads the stored tool library and the packaged catalogs.
    pub(super) fn load_tools(&mut self) {
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = storage.load_tools().await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.tools_loaded(result)))).await;
        });
        self.load_catalogs();
    }

    fn load_catalogs(&mut self) {
        if self.state.tools.catalogs_loading {
            return;
        }
        self.state.tools.catalogs_loading = true;
        let port = self.services.tool_catalogs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = port.catalogs().await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.catalogs_loaded(result)))).await;
        });
    }

    fn catalogs_loaded(&mut self, result: Result<ToolCatalogs, HostError>) {
        let tools = &mut self.state.tools;
        tools.catalogs_loading = false;
        match result {
            Ok(ToolCatalogs { catalogs, error }) => {
                if let Some(error) = &error {
                    log::warn!("some tool catalogs could not be read: {error}");
                }
                let all = catalogs.iter().flat_map(|catalog| catalog.tools.iter().cloned()).collect();
                tools.catalogs = catalogs.into();
                tools.catalogs_error = error;
                self.services.import.set_catalog(all);
            }
            Err(HostError::NotAvailable(reason)) => log::info!("no tool catalogs: {reason}"),
            Err(error) => tools.catalogs_error = Some(error.to_string()),
        }
        self.merge_tools();
    }

    /// The stored library replaces the new project's, without an undo step (what storage holds
    /// is no edit to undo); nothing stored keeps the starter tools. Changes are saved from then.
    fn tools_loaded(&mut self, result: Result<Loaded<ToolLibrary>, HostError>) {
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(HostError::NotAvailable(reason)) => {
                log::info!("the tool library is not stored: {reason}");
                return;
            }
            Err(error) => {
                // Nothing is written over a library that could not be read.
                self.notice(
                    NoticeLevel::Warning,
                    LibraryReason::ToolLibraryUnread { error: error.to_string() },
                );
                return;
            }
        };
        let Loaded { data, issues } = loaded;
        self.state.libraries.issues.extend(issues);
        self.state.libraries.tools = Some(data.clone());
        self.state.tools.loaded = true;
        if data.tools.is_empty() {
            // Nothing stored yet: the starter library stays, and is saved with the next change.
            self.state.tools.stored = Some((Vec::new(), None));
            self.library_changed();
            return;
        }
        let library = (data.tools, data.default_tool);
        self.state.tools.stored = Some(library.clone());
        self.put_library(library.0, library.1);
    }

    /// Puts `tools` in the open project as its library without an undo step, keeping it saved
    /// when it was.
    fn put_library(&mut self, tools: Vec<Tool>, default_tool: Option<String>) {
        let engine = self.services.workspace.clone();
        let doc = self.state.workspace.doc.clone();
        let edit = Edit::LibraryTools { tools, default_tool: Some(default_tool) };
        let next = match catch_unwind(AssertUnwindSafe(|| engine.apply(&doc, &edit))) {
            Ok(Ok(next)) => next,
            Ok(Err(refusal)) => {
                self.notice_with(NoticeLevel::Warning, LibraryReason::ToolLibraryNotTaken, |notice| {
                    notice.description = Some(refusal.reason)
                });
                return;
            }
            Err(_) => {
                log::error!("the workspace engine panicked taking in the tool library");
                return;
            }
        };
        if engine.same_for_undo(&self.state.workspace.saved, &doc) {
            self.state.workspace.saved = next.clone();
        }
        self.set_doc(next);
    }

    /// After every change to the project: a project that replaced the last one takes the app's
    /// library, with the tools its setups use that the library lacks; a
    /// changed library is merged again for the list, and saved.
    pub(super) fn library_changed(&mut self) {
        let workspace = &self.state.workspace;
        let replaced = self.state.tools.seen_saved.as_ref().is_none_or(|seen| !seen.same(&workspace.saved));
        if replaced {
            self.state.tools.seen_saved = Some(workspace.saved.clone());
        }
        let outline = &workspace.outline;
        let opened = replaced && workspace.saved.same(&workspace.doc) && self.state.tools.loaded;
        if opened
            && let Some((tools, default_tool)) = self.state.tools.stored.clone()
            && !tools.is_empty()
            && outline.tools != tools
        {
            let used: HashSet<&str> = outline
                .setups
                .iter()
                .flat_map(|plate| plate.tools.iter().filter_map(|entry| entry.tool.as_deref()))
                .collect();
            let added: Vec<Tool> = outline
                .tools
                .iter()
                .filter(|tool| {
                    used.contains(tool.id.as_str()) && !tools.iter().any(|known| known.id == tool.id)
                })
                .cloned()
                .collect();
            let mut library = tools;
            library.extend(added);
            return self.put_library(library, default_tool);
        }
        // Compared in place: most changes to a project leave its library as it was.
        let same = |seen: &Option<(Vec<Tool>, Option<String>)>, tools: &[Tool]| {
            seen.as_ref().is_some_and(|(seen, default)| seen == tools && *default == outline.default_tool)
        };
        // The library keeps the user's own tools; the tools programs describe stay with the project.
        let own: Vec<Tool> = outline.tools.iter().filter(|tool| !is_program_tool(tool)).cloned().collect();
        let merged = same(&self.state.tools.merged_from, &outline.tools);
        let stored = same(&self.state.tools.stored, &own);
        if merged && (stored || !self.state.tools.loaded) {
            return;
        }
        let default_tool = outline.default_tool.clone();
        if !merged {
            self.state.tools.merged_from = Some((outline.tools.clone(), default_tool.clone()));
            self.merge_tools();
        }
        if self.state.tools.loaded && !stored {
            self.state.tools.stored = Some((own.clone(), default_tool.clone()));
            self.save_tools(own, default_tool);
        }
    }

    fn save_tools(&mut self, tools: Vec<Tool>, default_tool: Option<String>) {
        let library = ToolLibrary { tools, default_tool };
        self.state.libraries.tools = Some(library.clone());
        let storage = self.services.storage.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            match storage.save_tools(library).await {
                Ok(()) => {}
                Err(HostError::NotAvailable(reason)) => {
                    log::info!("the tool library is not stored: {reason}")
                }
                Err(error) => {
                    let message = LibraryReason::ToolLibraryUnsaved { error: error.to_string() };
                    inbox
                        .post(Event::Done(Box::new(move |core: &mut Core| {
                            core.notice(NoticeLevel::Warning, message);
                        })))
                        .await;
                }
            }
        });
        self.io_tasks.push(task);
    }

    /// Merges the project's library with the catalogs off the UI thread; the latest merge wins.
    fn merge_tools(&mut self) {
        let tools = &mut self.state.tools;
        tools.merge_generation += 1;
        let generation = tools.merge_generation;
        let stored = self.state.workspace.outline.tools.clone();
        let catalogs = tools.catalogs.clone();
        let port = self.services.tool_catalogs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let merged = tokio::task::spawn_blocking(move || port.merge(&stored, &catalogs)).await;
            match merged {
                Ok(entries) => {
                    let done = move |core: &mut Core| core.tools_merged(generation, entries);
                    inbox.post(Event::Done(Box::new(done))).await;
                }
                Err(error) => log::error!("merging the tool library stopped: {error}"),
            }
        });
    }

    fn tools_merged(&mut self, generation: u64, entries: Vec<LibraryEntry>) {
        let tools = &mut self.state.tools;
        if generation != tools.merge_generation {
            return;
        }
        tools.entries = entries.into();
        tools.revision += 1;
    }

    // -----------------------------------------------------------------------------------------
    // The dialog

    /// Opens the tool library to choose the tool for one of a setup's numbers. A probe slot
    /// opens on probes unless the tool in it is of another type; any tool can still be chosen.
    fn assign_tool(&mut self, plate: SetupId, number: Option<i64>) {
        let entry = self
            .state
            .workspace
            .outline
            .setup(&plate)
            .and_then(|outline| outline.tools.iter().find(|entry| entry.number == number).cloned());
        let assigned = entry.as_ref().and_then(|entry| entry.tool.clone());
        let in_use = assigned.as_deref().and_then(|id| self.state.tools.entry(id));
        let probe_slot = entry.as_ref().is_some_and(|entry| entry.probe_slot);
        let recommended = probe_slot && in_use.is_none_or(|entry| entry.tool.kind == ToolKind::Probe);
        // Open on the tool the number holds, where the library has it.
        let selected = assigned.filter(|id| self.state.tools.entry(id).is_some());
        let dialog = &mut self.state.tools.dialog;
        *dialog = Default::default();
        dialog.assign = Some((plate, number));
        dialog.scope = ToolScope::Recent;
        dialog.kind = recommended.then(|| ToolKind::Probe.name().to_owned());
        dialog.selected = selected;
        self.state.shell.dialog = Some(Dialog::ToolLibrary);
    }

    /// Opens the tool library to choose the tool to load in the spindle: on the tool a flow's
    /// Tool Selection needs (the selected setup's table entry of that number, else the library
    /// tool numbered so), else the one chosen before, else the one the machine holds.
    fn load_tool(&mut self) {
        let needed = needed_number(&self.state);
        let numbered = |number: i64| {
            let entry = self.state.workspace.outline.selected_setup().and_then(|plate| {
                plate.tools.iter().find(|entry| entry.number == Some(number))?.tool.clone()
            });
            let tools = &self.state.tools.entries;
            entry.or_else(|| {
                tools
                    .iter()
                    .find(|entry| entry.tool.post_process.number == Some(number))
                    .map(|entry| entry.tool.id.clone())
            })
        };
        let picked =
            self.state.device.tool_pick.as_ref().filter(|(number, _)| needed.is_none_or(|n| n == *number));
        // Without a choice or a need, the tool the machine holds.
        let held =
            self.state.machine.snapshot.telemetry.as_ref().and_then(|t| t.tool_number()).map(i64::from);
        let picked = picked.map(|(_, id)| id.clone()).or_else(|| needed.or(held).and_then(numbered));
        let picked = picked.filter(|id| self.state.tools.entry(id).is_some());
        let dialog = &mut self.state.tools.dialog;
        *dialog = Default::default();
        dialog.load = true;
        dialog.scope = ToolScope::Recent;
        dialog.selected = picked;
        self.state.shell.dialog = Some(Dialog::ToolLibrary);
    }

    /// Runs `action` now, or once unsaved edits are saved or discarded.
    fn guard_tools(&mut self, action: ToolsCmd) {
        if dirty(&self.state.tools) {
            self.state.tools.dialog.pending = Some(action);
            return;
        }
        self.run_tools_action(action);
    }

    fn run_tools_action(&mut self, action: ToolsCmd) {
        let dialog = &mut self.state.tools.dialog;
        dialog.status = None;
        dialog.errors.clear();
        match action {
            ToolsCmd::Select(id) => {
                dialog.selected = Some(id);
                dialog.draft = None;
            }
            ToolsCmd::New => {
                let all = self.all_tools();
                let tool = self.services.tool_catalogs.new_tool(&all);
                self.reveal_my_tools();
                let dialog = &mut self.state.tools.dialog;
                dialog.selected = Some(tool.id.clone());
                dialog.draft = Some(tool);
                dialog.tab = Default::default();
            }
            ToolsCmd::Duplicate => {
                let Some(original) = self.editing_tool() else { return };
                let all = self.all_tools();
                let copy = self.services.tool_catalogs.duplicate(&original, &all);
                self.reveal_my_tools();
                let dialog = &mut self.state.tools.dialog;
                dialog.selected = Some(copy.id.clone());
                dialog.draft = Some(copy);
            }
            ToolsCmd::Delete => self.delete_tool(),
            ToolsCmd::Close => {
                self.state.tools.dialog = Default::default();
                if self.state.shell.dialog == Some(Dialog::ToolLibrary) {
                    self.state.shell.dialog = None;
                }
            }
            ToolsCmd::Import(path) => self.import_tools(path),
            ToolsCmd::Export(path) => self.export_tools(path),
            // Only the actions above wait on unsaved edits.
            _ => {}
        }
    }

    fn answer_tools_pending(&mut self, choice: ToolsPendingChoice) {
        let Some(pending) = self.state.tools.dialog.pending.take() else { return };
        match choice {
            ToolsPendingChoice::Save => {
                if self.save_tool() {
                    self.run_pending_tools_action(pending);
                } else {
                    self.state.tools.dialog.pending = Some(pending);
                }
            }
            ToolsPendingChoice::Discard => {
                self.state.tools.dialog.draft = None;
                self.run_pending_tools_action(pending);
            }
            ToolsPendingChoice::Cancel => {}
        }
    }

    /// An action that waited on unsaved edits, once they are saved or discarded: as the tool
    /// rules allow it now.
    fn run_pending_tools_action(&mut self, action: ToolsCmd) {
        let available = tools_command(&self.state, &action);
        if !available.allowed {
            return self.refuse(available);
        }
        self.run_tools_action(action);
    }

    /// The editor's values: kept only while they differ from the tool's. A catalog's unchanged
    /// tool is read-only (`availability::tools`): Copy to My tools makes one to change.
    fn draft_tool(&mut self, tool: Tool) {
        let Some(id) = self.editing_id() else { return };
        let entry = self.state.tools.entry(&id).cloned();
        let dialog = &mut self.state.tools.dialog;
        dialog.status = None;
        dialog.draft = match entry {
            Some(entry) if entry.tool == tool => None,
            _ => Some(tool),
        };
    }

    /// Saves the edited tool to the library; false when there was nothing to save or the
    /// library refused it.
    fn save_tool(&mut self) -> bool {
        let Some(draft) = self.state.tools.dialog.draft.clone() else { return false };
        let mut library = self.state.workspace.outline.tools.clone();
        match library.iter_mut().find(|tool| tool.id == draft.id) {
            Some(tool) => *tool = draft.clone(),
            None => library.push(draft.clone()),
        }
        let before = self.state.workspace.doc.clone();
        self.edit(Edit::LibraryTools { tools: library, default_tool: None });
        if self.state.workspace.doc.same(&before) {
            return false;
        }
        let dialog = &mut self.state.tools.dialog;
        dialog.draft = None;
        dialog.status = Some(ToolStatus::Saved);
        dialog.errors.clear();
        true
    }

    /// Saves pending edits first, then makes the edited tool the default (and the setup's, when
    /// assigning) in one change, and closes. A catalog tool is copied into the library the first
    /// time it is used.
    fn use_tool(&mut self) {
        if dirty(&self.state.tools) && !self.save_tool() {
            return;
        }
        let Some(id) = self.editing_id() else { return };
        self.remember_tool(&id);
        if self.state.tools.dialog.load {
            // The tool to load: a strategy's run takes the probe chosen; else by the number the
            // setup's program changes to it, the project not changed.
            if !self.flow_probe_chosen(&id) {
                let Some(number) = load_number(&self.state, &id) else { return };
                self.state.device.tool_pick = Some((number, id));
            }
            self.state.tools.dialog = Default::default();
            if self.state.shell.dialog == Some(Dialog::ToolLibrary) {
                self.state.shell.dialog = None;
            }
            return;
        }
        let mut library = self.state.workspace.outline.tools.clone();
        if !library.iter().any(|tool| tool.id == id)
            && let Some(entry) = self.state.tools.entry(&id)
        {
            library.push(entry.tool.clone());
        }
        let default = Edit::LibraryTools { tools: library, default_tool: Some(Some(id.clone())) };
        let edit = match self.state.tools.dialog.assign.clone() {
            Some((plate, number)) => Edit::Batch {
                edits: vec![default, Edit::ToolAssign { setup: plate, number, tool: Some(id) }],
            },
            None => default,
        };
        let before = self.state.workspace.doc.clone();
        self.edit(edit);
        let refused = self.exec.as_ref().is_some_and(|exec| exec.refused.is_some());
        if refused && self.state.workspace.doc.same(&before) {
            return;
        }
        self.state.tools.dialog = Default::default();
        if self.state.shell.dialog == Some(Dialog::ToolLibrary) {
            self.state.shell.dialog = None;
        }
    }

    /// Deletes the edited tool from the library and opens the first one left. Choosing a tool
    /// for a setup selects no other: the setup keeps the dangling entry.
    fn delete_tool(&mut self) {
        let Some(id) = self.editing_id() else { return };
        let remaining: Vec<Tool> =
            self.state.workspace.outline.tools.iter().filter(|tool| tool.id != id).cloned().collect();
        let next = remaining.first().map(|tool| tool.id.clone());
        let before = self.state.workspace.doc.clone();
        self.edit(Edit::LibraryTools { tools: remaining, default_tool: None });
        if self.state.workspace.doc.same(&before) {
            return;
        }
        let dialog = &mut self.state.tools.dialog;
        dialog.deleted = self.state.workspace.history.latest_step();
        dialog.selected = next;
        dialog.draft = None;
    }

    /// Undoes the deletion's own step while it is still the latest, like a removal's toast.
    fn undo_delete_tool(&mut self) {
        let Some(step) = self.state.tools.dialog.deleted.take() else { return };
        match self.state.workspace.history.undo(Some(step)) {
            Some(doc) => self.restore(doc),
            None if self.state.workspace.history.holds(step) => {
                self.notice(NoticeLevel::Info, ProjectReason::NewerChanges)
            }
            None => {}
        }
    }

    // -----------------------------------------------------------------------------------------
    // Import and export

    fn import_tools(&mut self, path: Option<PathBuf>) {
        let dialog = &mut self.state.tools.dialog;
        dialog.busy = Some(ProgressReason::ImportingLibrary.into());
        dialog.import_notes.clear();
        let library = self.state.workspace.outline.tools.clone();
        let dialogs = self.services.dialogs.clone();
        let files = self.services.files.clone();
        let port = self.services.tool_catalogs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let path = match path {
                Some(path) => Some(path),
                None => {
                    let filter = FileFilter::new("Tool library", LIBRARY_EXTENSIONS);
                    dialogs.open_files("Import tool library".to_owned(), filter).await.into_iter().next()
                }
            };
            let result = match path {
                None => Ok(None),
                Some(path) => {
                    let name = path
                        .file_name()
                        .map_or_else(|| "tools.json".to_owned(), |n| n.to_string_lossy().into_owned());
                    match files.read(path).await {
                        Ok(bytes) => port.import(bytes, name, library).await.map(Some),
                        Err(error) => Err(error),
                    }
                }
            };
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.tools_imported(result)))).await;
        });
    }

    fn tools_imported(&mut self, result: Result<Option<ToolImport>, HostError>) {
        self.state.tools.dialog.busy = None;
        let import = match result {
            Ok(Some(import)) => import,
            Ok(None) => return,
            Err(error) => {
                self.state.tools.dialog.errors =
                    vec![LibraryReason::LibraryNotImported { error: library_error(error) }.into()];
                return;
            }
        };
        let first = import.tools.first().map(|tool| tool.id.clone());
        let added = import.tools.len();
        let mut library = self.state.workspace.outline.tools.clone();
        library.extend(import.tools);
        if added > 0 {
            self.edit(Edit::LibraryTools { tools: library, default_tool: None });
        }
        self.reveal_my_tools();
        let dialog = &mut self.state.tools.dialog;
        if let Some(first) = first {
            dialog.selected = Some(first);
            dialog.draft = None;
        }
        dialog.status = Some(ToolStatus::Imported { added, skipped: import.skipped });
        dialog.errors.clear();
        dialog.import_notes = import.warnings;
    }

    fn export_tools(&mut self, path: Option<PathBuf>) {
        self.state.tools.dialog.busy = Some(ProgressReason::ExportingLibrary.into());
        let tools = self.state.workspace.outline.tools.clone();
        let dialogs = self.services.dialogs.clone();
        let files = self.services.files.clone();
        let port = self.services.tool_catalogs.clone();
        let inbox = self.inbox.clone();
        let suggested = format!("openspindle-tool-library-{}.{EXPORT_EXTENSION}", today());
        let task = self.spawn(async move {
            let path = match path {
                Some(path) => Some(path),
                None => {
                    let filter = FileFilter::new("Tool library", &[EXPORT_EXTENSION]);
                    dialogs.save_file("Export tool library".to_owned(), suggested, filter).await
                }
            };
            let result = match path {
                None => Ok(false),
                Some(path) => match port.export(tools).await {
                    Ok(bytes) => files.write(path, bytes).await.map(|()| true),
                    Err(error) => Err(error),
                },
            };
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.tools_exported(result)))).await;
        });
        self.io_tasks.push(task);
    }

    fn tools_exported(&mut self, result: Result<bool, HostError>) {
        let dialog = &mut self.state.tools.dialog;
        dialog.busy = None;
        match result {
            Ok(true) => dialog.status = Some(ToolStatus::Exported),
            Ok(false) => dialog.status = Some(ToolStatus::ExportCanceled),
            Err(error) => {
                dialog.errors = vec![LibraryReason::LibraryNotExported { error: library_error(error) }.into()]
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Helpers

    /// Shows the user's own tools unfiltered, as after adding one.
    fn reveal_my_tools(&mut self) {
        let dialog = &mut self.state.tools.dialog;
        dialog.search.clear();
        dialog.kind = None;
        dialog.shank = None;
        dialog.scope = ToolScope::Mine;
    }

    /// Library and catalog tools, for new tools' unique ids.
    fn all_tools(&self) -> Vec<Tool> {
        self.state.tools.entries.iter().map(|entry| entry.tool.clone()).collect()
    }

    fn editing_id(&self) -> Option<String> {
        self.state.tools.editing_id()
    }

    fn editing_tool(&self) -> Option<Tool> {
        let tools = &self.state.tools;
        let id = self.editing_id()?;
        match &tools.dialog.draft {
            Some(draft) => Some(draft.clone()),
            None => tools.entry(&id).map(|entry| entry.tool.clone()).or_else(|| {
                // Saved a moment ago: the list's merge has not caught up with the library yet.
                self.state.workspace.outline.tools.iter().find(|tool| tool.id == id).cloned()
            }),
        }
    }
}

/// A library file's failure in the dialog's words.
fn library_error(error: HostError) -> Option<String> {
    match error {
        HostError::Refused(message) | HostError::Format(message) | HostError::NotAvailable(message) => {
            Some(message)
        }
        HostError::Io { message, .. } if !message.is_empty() => Some(message),
        _ => None,
    }
}

/// Today's date, UTC, as "2026-10-17".
fn today() -> String {
    let days = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() / 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether `tool` is one an NC program described, kept with the project and not in the library.
pub(crate) fn is_program_tool(tool: &Tool) -> bool {
    tool.source.as_ref().is_some_and(|source| source.format == openspindle_ports::ToolSourceFormat::Program)
}
