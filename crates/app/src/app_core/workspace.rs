//! The project: edits, undo and redo, new, open and save, and the file dialogs they ask.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::ProjectReason;
use openspindle_ports::composition::OccurrenceEdit;

use crate::command::{Source, edit_spec};

/// How far a reported work offset may wander, mm, before it has moved: rounding noise.
const WORK_OFFSET_NOISE: f64 = 0.001;

impl Core {
    /// Takes in a new document: its outline, dirtiness, toolpaths, models and playback.
    pub(super) fn set_doc(&mut self, doc: WorkspaceDoc) {
        self.state.workspace.doc = doc;
        self.state.workspace.placed = self.placed();
        self.refresh();
    }

    /// The document as the connected machine has it.
    fn placed(&self) -> WorkspaceDoc {
        let workspace = &self.state.workspace;
        match &workspace.work_offset {
            Some((device, at)) => self.services.workspace.on_machine(&workspace.doc, device, *at),
            None => workspace.doc.clone(),
        }
    }

    /// The machine's work offset moved, or a machine came or went: what is shown and checked
    /// follows it. The document stays as it is.
    pub(super) fn follow_work_offset(&mut self) {
        let snapshot = &self.state.machine.snapshot;
        let at = snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.work_origin);
        let live = snapshot
            .connection
            .device
            .as_ref()
            .zip(at)
            .map(|(device, at)| (device.machine_id(), [at.x, at.y]));
        let same = match (&live, &self.state.workspace.work_offset) {
            (Some((device, [x, y])), Some((known, [kx, ky]))) => {
                device == known && (x - kx).hypot(y - ky) <= WORK_OFFSET_NOISE
            }
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.state.workspace.work_offset = live;
        self.state.workspace.placed = self.placed();
        self.refresh();
    }

    pub(super) fn refresh(&mut self) {
        match self.services.workspace.outline(&self.state.workspace.placed) {
            Ok(outline) => {
                let before = self.state.workspace.outline.setups.iter().map(|p| &p.id);
                if !before.eq(outline.setups.iter().map(|p| &p.id)) {
                    // Picks name setups by position in the scene: they mean nothing any more.
                    self.state.view.hover = None;
                    self.state.view.highlight = None;
                }
                let before = &self.state.workspace.outline;
                let added = outline.setups.iter().any(|plate| before.setup(&plate.id).is_none());
                self.state.workspace.outline = outline;
                // An import (or an edit) that adds a setup shows it.
                if added {
                    self.open_project();
                }
            }
            Err(error) => self.notice(NoticeLevel::Error, ProjectReason::Unread { error: error.to_string() }),
        }
        self.update_dirty();
        self.refresh_toolpaths();
        self.refresh_models();
        self.refresh_images();
        self.refresh_playback();
        self.expire_approvals(true);
        self.library_changed();
    }

    /// Opens the project's document, once a project is opened or made or a setup added; it
    /// shows in place of Home.
    pub(super) fn open_project(&mut self) {
        let id = self.open_document(DocumentSubject::Project);
        if self.state.shell.page == Page::Home {
            self.show_page(Page::Document(id));
        }
    }

    pub(super) fn update_dirty(&mut self) {
        let workspace = &self.state.workspace;
        self.state.workspace.dirty = !self.services.workspace.same_for_undo(&workspace.saved, &workspace.doc);
    }

    /// Replaces the project as a whole (new or opened): another project session, no undo steps,
    /// not dirty, viewers refit.
    pub(super) fn replace_doc(&mut self, doc: WorkspaceDoc, view: ProjectView, file: Option<PathBuf>) {
        self.end_project_session();
        let workspace = &mut self.state.workspace;
        workspace.history.clear();
        workspace.saved = doc.clone();
        workspace.file = file;
        self.state.view.hidden = view
            .hidden
            .into_iter()
            .map(|hidden| match hidden {
                HiddenItem::Node { setup: plate, node } => ItemRef::Node { setup: SetupId::new(plate), node },
                HiddenItem::Operation { setup: plate, operation } => {
                    ItemRef::Operation { setup: SetupId::new(plate), operation: OperationId::new(operation) }
                }
            })
            .collect();
        self.state.view.visibility = view.visibility;
        self.state.job.last_run = None;
        self.state.job.start = None;
        // The new project's setups follow the anchors read before it came.
        self.state.anchors.followed = None;
        self.state.anchors.tool_setter_followed = None;
        // Models that failed are fetched again for the new project.
        self.state.models.retain(|_, slot| !matches!(slot, Slot::Failed(_)));
        self.state.view.hover = None;
        self.state.view.highlight = None;
        for viewport in self.state.view.viewports.values_mut() {
            viewport.fit_pending = true;
            viewport.pending_bounds = None;
        }
        self.set_doc(doc);
    }

    pub(super) fn edit(&mut self, edit: Edit) {
        if let Err(reason) = self.try_edit(edit) {
            self.refuse_with(reason);
        }
    }

    /// Applies `edit`, or says why it was not applied (for the caller to say).
    pub(super) fn try_edit(&mut self, edit: Edit) -> Result<(), Reason> {
        if self.state.work.is(&Work::OpenProject) {
            return Err(ProjectReason::Opening.into());
        }
        let engine = self.services.workspace.clone();
        let before = self.state.workspace.doc.clone();
        let undoable = undo_notice(&self.state.workspace.outline, &edit);
        let spec = edit_spec(&edit);
        // Documents are immutable: an engine that panics leaves `before` as it was.
        let after = match catch_unwind(AssertUnwindSafe(|| engine.apply(&before, &edit))) {
            Ok(Ok(after)) => after,
            Ok(Err(refusal)) => return Err(refusal.reason),
            Err(_) => {
                log::error!("the workspace engine panicked applying {}", spec.id);
                return Err(ProjectReason::EditFailed.into());
            }
        };
        if after.same(&before) {
            return Ok(());
        }
        // Following what the connected machine reports or the Models library holds is not a
        // change of the user's: a project without unsaved changes stays without them.
        let follows = matches!(spec.source, Source::Follow | Source::Library);
        if follows && engine.same_for_undo(&self.state.workspace.saved, &before) {
            self.state.workspace.saved = after.clone();
        }
        let libraries = self.state.workspace.libraries.clone();
        let (before, after_state) = (
            Undoable { doc: before, libraries: libraries.clone() },
            Undoable { doc: after.clone(), libraries },
        );
        let history = &mut self.state.workspace.history;
        if spec.source.is_noted() {
            // The selection, what the machine reported and what pcb2gcode made outlast undo and
            // redo: they are noted, and replayed on what they restore.
            history.note(before, after_state, move |state: &Undoable| {
                let doc = catch_unwind(AssertUnwindSafe(|| engine.apply(&state.doc, &edit)))
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_else(|| state.doc.clone());
                Undoable { doc, libraries: state.libraries.clone() }
            });
        } else {
            let origin = self.exec.as_ref().map(|exec| exec.origin.clone()).unwrap_or_default();
            let step = history.record(
                before,
                after_state,
                merge_key(&edit),
                (spec.label, &origin),
                self.clock.now(),
            );
            if let Some(exec) = &mut self.exec {
                exec.step = step;
            }
            // A removal says what it removed, with Undo while its step is the latest.
            if let (Some(step), Some(message)) = (step, undoable) {
                self.notice_with(NoticeLevel::Info, message, |notice| {
                    notice.action = Some(Command::UndoStep(step));
                    notice.action_label = Some("Undo".to_owned());
                });
            }
        }
        self.set_doc(after);
        Ok(())
    }

    pub(super) fn undo(&mut self) {
        let availability = self.availability(&Command::Undo);
        if !availability.allowed {
            return self.refuse(availability);
        }
        if let Some(doc) = self.state.workspace.history.undo(None) {
            self.restore(doc);
        }
    }

    /// Undoes `step` while it is the latest.
    pub(super) fn undo_step(&mut self, step: StepId) {
        let availability = self.availability(&Command::UndoStep(step));
        if !availability.allowed {
            return self.refuse(availability);
        }
        if let Some(doc) = self.state.workspace.history.undo(Some(step)) {
            self.restore(doc);
        }
    }

    pub(super) fn redo(&mut self) {
        let availability = self.availability(&Command::Redo);
        if !availability.allowed {
            return self.refuse(availability);
        }
        if let Some(doc) = self.state.workspace.history.redo() {
            self.restore(doc);
        }
    }

    /// Records a change of the libraries to `after`, labelled `label` (an edit of a model of the
    /// user's own, or of the Materials library), from `before`: the libraries as they were, with
    /// what it changes as it was. One undo step; the project stays as it is.
    pub(super) fn record_libraries(
        &mut self,
        label: &str,
        key: Option<String>,
        before: UndoLibraries,
        after: UndoLibraries,
    ) {
        let doc = self.state.workspace.doc.clone();
        let after = Arc::new(after);
        let origin = self.exec.as_ref().map(|exec| exec.origin.clone()).unwrap_or_default();
        let step = self.state.workspace.history.record(
            Undoable { doc: doc.clone(), libraries: Arc::new(before) },
            Undoable { doc, libraries: after.clone() },
            key,
            (label, &origin),
            self.clock.now(),
        );
        if let Some(exec) = &mut self.exec {
            exec.step = step;
        }
        self.state.workspace.libraries = after;
    }

    /// Takes in a state undo or redo restored: the user's models and the Materials library kept
    /// as it has them where they differ from now, and the project, keeping the setup selected
    /// now when it has it.
    pub(super) fn restore(&mut self, restored: Undoable) {
        let Undoable { doc: restored, libraries } = restored;
        let now = self.state.workspace.libraries.clone();
        for (id, model) in &libraries.models {
            let changed = now.models.get(id).is_some_and(|held| !Arc::ptr_eq(held, model) && held != model);
            let own =
                self.state.model_library.list.iter().flatten().any(|info| info.id == *id && !info.bundled);
            if changed && own {
                self.put_model(model.as_ref().clone(), false);
            }
        }
        if let Some(materials) = &libraries.materials
            && now.materials.as_ref().is_none_or(|held| !Arc::ptr_eq(held, materials))
        {
            self.keep_materials(materials.as_ref().clone());
        }
        self.state.workspace.libraries = libraries;
        let engine = self.services.workspace.clone();
        let current = self.state.workspace.outline.selected.clone();
        let mut doc = restored;
        if let Ok(outline) = engine.outline(&doc)
            && outline.selected != current
            && let Some(plate) = current.filter(|id| outline.setup(id).is_some())
            && let Ok(selected) = engine.apply(&doc, &Edit::SelectSetup(Some(plate)))
        {
            doc = selected;
        }
        self.set_doc(doc);
    }

    pub(super) fn project(&mut self, cmd: ProjectCmd) {
        let availability = self.availability(&Command::Project(cmd.clone()));
        if !availability.allowed {
            return self.refuse(availability);
        }
        match cmd {
            ProjectCmd::New => self.unless_unsaved(Pending::New),
            ProjectCmd::Open(path) => self.unless_unsaved(Pending::Open(path)),
            ProjectCmd::Save => match self.state.workspace.file.clone() {
                Some(path) => self.start_save(path, None, None),
                None => self.ask_file(FilePurpose::SaveAs { then: None }),
            },
            ProjectCmd::SaveAs(Some(path)) => self.start_save(path, None, None),
            ProjectCmd::SaveAs(None) => self.ask_file(FilePurpose::SaveAs { then: None }),
        }
    }

    /// Goes on with `pending`, or asks first when it would drop unsaved changes.
    pub(super) fn unless_unsaved(&mut self, pending: Pending) {
        if self.has_unsaved_changes() {
            self.state.shell.dialog = Some(Dialog::UnsavedChanges(pending));
        } else {
            self.go_on(pending);
        }
    }

    /// Does what waited on unsaved changes.
    pub(super) fn go_on(&mut self, pending: Pending) {
        match pending {
            Pending::New => {
                let doc = self.services.workspace.new_project();
                self.replace_doc(doc, ProjectView::default(), None);
                self.open_project();
            }
            Pending::CloseProject => {
                let doc = self.services.workspace.new_project();
                self.replace_doc(doc, ProjectView::default(), None);
                self.close_document(DocumentSubject::Project);
            }
            Pending::Open(Some(path)) => self.start_open(path, None),
            Pending::Open(None) => self.ask_file(FilePurpose::Open),
            // Only a save goes on with it (the Saved arm, with the saved path).
            Pending::Close => {
                if self.state.machine.snapshot.job_active() {
                    // The job keeps running without the app: ask before quitting.
                    self.state.shell.dialog = Some(Dialog::ConfirmQuitWhileRunning);
                } else {
                    self.state.shell.close_approved = true;
                }
            }
        }
    }

    /// Opens the project at `path`, as `task` (a new one when None).
    pub(super) fn start_open(&mut self, path: PathBuf, task: Option<TaskId>) {
        let task = task.unwrap_or_else(|| self.new_task("Open project"));
        self.open_request += 1;
        let request = self.open_request;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.start_work(Work::OpenProject, ProgressReason::Opening { name });
        let projects = self.services.projects.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = projects.open(path.clone()).await;
            inbox.post(Event::Opened { task, request, path, result }).await;
        });
    }

    /// Saves the project to `path`, as `task` (a new one when None), then does `then`.
    pub(super) fn start_save(&mut self, path: PathBuf, then: Option<Pending>, task: Option<TaskId>) {
        if self.state.work.is(&Work::SaveProject) {
            let reason = ProjectReason::Saving;
            if let Some(task) = task {
                self.finish_task(task, TaskStatus::Failed(reason.clone().into()));
            }
            return self.refuse_with(reason);
        }
        let task = task.unwrap_or_else(|| self.new_task("Save project"));
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.start_work(Work::SaveProject, ProgressReason::Saving { name });
        let doc = self.state.workspace.doc.clone();
        let view = self.project_view();
        let session = self.session;
        let projects = self.services.projects.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            let result = projects.save(doc.clone(), view, path.clone()).await;
            inbox.post(Event::Saved { task, session, doc, path, then, result }).await;
        });
        self.io_tasks.push(task);
    }

    /// What the project's 3D views show, as it saves it: the nodes and operations hidden by
    /// their eyes.
    fn project_view(&self) -> ProjectView {
        let hidden = self
            .state
            .view
            .hidden
            .iter()
            .filter_map(|item| match item {
                ItemRef::Node { setup: plate, node } => {
                    Some(HiddenItem::Node { setup: plate.as_str().to_owned(), node: node.clone() })
                }
                ItemRef::Operation { setup: plate, operation } => Some(HiddenItem::Operation {
                    setup: plate.as_str().to_owned(),
                    operation: operation.as_str().to_owned(),
                }),
                _ => None,
            })
            .collect();
        ProjectView { visibility: self.state.view.visibility, hidden }
    }

    /// Asks for a path with the file dialog; its answer comes back as `Event::FileChosen`.
    pub(super) fn ask_file(&mut self, purpose: FilePurpose) {
        let dialog = file_dialog(&self.state);
        if !dialog.allowed {
            return self.refuse(dialog);
        }
        let label = match purpose {
            FilePurpose::Open => "Open project",
            FilePurpose::SaveAs { .. } => "Save project",
            FilePurpose::Export(export) => export.label(),
        };
        let task = self.new_task(label);
        self.state.workspace.file_dialog = true;
        let inbox = self.inbox.clone();
        let dialogs = self.services.dialogs.clone();
        let suggested = self.suggested_name();
        self.spawn(async move {
            let path = match &purpose {
                FilePurpose::Open => dialogs.open_project().await,
                FilePurpose::SaveAs { .. } => dialogs.save_project(suggested).await,
                FilePurpose::Export(export) => {
                    dialogs.save_file(export.label().to_owned(), export.file_name(), export.filter()).await
                }
            };
            inbox.post(Event::FileChosen { task, purpose, path }).await;
        });
    }

    /// The name a save dialog suggests: the file's own, else the project's.
    pub(super) fn suggested_name(&self) -> String {
        let file = self.state.workspace.file.as_ref();
        file.and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.state.workspace.outline.name.clone())
    }
}

/// What an edit sets, so that quick edits of one value (typing a name, dragging an item) merge
/// into one step; None for edits that are steps of their own.
pub(super) fn merge_key(edit: &Edit) -> Option<String> {
    match edit {
        Edit::RenameSetup { setup: plate, .. } => Some(format!("setup.rename:{plate}")),
        Edit::RenameOperation { setup: plate, operation, .. } => {
            Some(format!("operation.rename:{plate}:{operation}"))
        }
        Edit::Occurrence { setup: plate, edit, .. } => match &**edit {
            OccurrenceEdit::Move { id, .. } => Some(format!("setup.occurrence.move:{plate}:{id}")),
            _ => None,
        },
        Edit::SavedPositionRename { position, .. } => Some(format!("savedPosition.rename:{position}")),
        _ => None,
    }
}

/// What a removal (or a move to another setup) says it did, before it is applied: "Removed
/// Setup 2.", "Moved Facing to Setup 1."; None for other edits.
fn undo_notice(outline: &Outline, edit: &Edit) -> Option<ProjectReason> {
    let operation = |plate: &SetupId, operation: &openspindle_ports::OperationId| {
        outline
            .setup(plate)?
            .operations
            .iter()
            .find(|item| &item.id == operation)
            .map(|item| item.label().to_owned())
    };
    match edit {
        Edit::SetupRemove { setup: plate } => {
            Some(ProjectReason::Removed { name: outline.setup(plate)?.label.clone() })
        }
        Edit::Occurrence { setup: plate, edit, .. } => match &**edit {
            OccurrenceEdit::Remove { id } => Some(ProjectReason::Removed {
                name: outline.setup(plate)?.use_node(id.as_str())?.name.clone(),
            }),
            _ => None,
        },
        Edit::OperationRemove { setup: plate, operation: id } => {
            Some(ProjectReason::Removed { name: operation(plate, id)? })
        }
        Edit::OperationMoveToSetup { setup: plate, operation: id, to_plate } => Some(ProjectReason::Moved {
            name: operation(plate, id)?,
            to: outline.setup(to_plate)?.label.clone(),
        }),
        Edit::SavedPositionRemove { position } => {
            let position = outline.saved_positions.iter().find(|item| &item.id == position)?;
            Some(ProjectReason::Removed { name: position.name.clone() })
        }
        _ => None,
    }
}
