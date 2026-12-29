//! The project's lifetime for background work. New and Open start another project session; work
//! started for the project reports back as a [`ProjectDone`] with the session it was started in,
//! and a result for an earlier session is dropped, ending its task as Cancelled. Application-wide
//! work (libraries, catalogs, preferences, the machine) is not tied to the project and still
//! posts `Event::Done`.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::state::LinkedFile;
use openspindle_ports::host::{ImportPlan, ImportTarget, PcbFailure, PcbResult};
use openspindle_ports::{HeightMap, OperationId, PartModel, PcbSource};

/// One project's lifetime: from New or Open until the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProjectSession(u64);

impl ProjectSession {
    /// The session of the project a core starts on.
    pub(super) fn first() -> Self {
        Self(1)
    }

    /// The session after this one.
    pub(super) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Where project-scoped work posts its result: the inbox, with the session it was started in.
/// The only way such work reports back ([`Core::project_post`]).
pub(super) struct ProjectPost {
    session: ProjectSession,
    inbox: Inbox,
}

impl ProjectPost {
    pub(super) async fn post(&self, done: ProjectDone) {
        self.inbox.post(Event::Project { session: self.session, done }).await;
    }
}

/// What a PCB file dialog was asked for.
pub(super) enum PcbChosen {
    /// The PCB dialog's source files, for `setup` (a new one when None).
    Files { setup: Option<SetupId> },
    /// The file to replace the operation's own with.
    Replace { setup: SetupId, operation: OperationId },
}

/// Project-scoped work finished, for the project session it was started in.
pub(super) enum ProjectDone {
    /// Import…'s file dialog closed.
    ImportChosen { task: TaskId, paths: Vec<PathBuf> },
    /// An import's plan came.
    #[allow(clippy::type_complexity)]
    ImportPlanned {
        generation: u64,
        task: TaskId,
        target: ImportTarget,
        result: Result<(Option<ImportPlan>, Vec<String>), String>,
    },
    /// A PCB file dialog closed.
    PcbChosen { chosen: PcbChosen, paths: Vec<PathBuf> },
    /// The PCB dialog's files were read, and its KiCad boards plotted; `notes` are what the
    /// plots said.
    PcbFilesRead { setup: Option<SetupId>, result: Result<Vec<PcbSource>, Reason>, notes: Vec<String> },
    /// An operation's file was read again.
    PcbSourceRead { setup: SetupId, operation: OperationId, revision: i64, result: Result<PcbSource, String> },
    /// A conversion finished.
    PcbConverted {
        setup: SetupId,
        operation: OperationId,
        revision: i64,
        result: Result<PcbResult, PcbFailure>,
    },
    /// The selected operation's linked file was checked: `key` is the operation, the file's path
    /// and the kept copy's hash.
    PcbLinkedChecked { key: (OperationId, PathBuf, String), state: LinkedFile },
    /// Retrieve's height map read came back.
    HeightMapRead { task: TaskId, result: Result<HeightMap, MachineError> },
    /// A setup's part model was read; `asked` when a file dialog asked for it.
    PartModelRead { setup: SetupId, asked: bool, read: Option<Result<PartModel, Reason>> },
}

impl Core {
    /// Where work started now for the project posts its result.
    pub(super) fn project_post(&self) -> ProjectPost {
        ProjectPost { session: self.session, inbox: self.inbox.clone() }
    }

    /// Project work finished in the current session: its area takes the result.
    pub(super) fn project_done(&mut self, done: ProjectDone) {
        match done {
            ProjectDone::ImportChosen { task, paths } => self.import_chosen(task, paths),
            ProjectDone::ImportPlanned { generation, task, target, result } => {
                self.import_planned(generation, task, target, result)
            }
            ProjectDone::PcbChosen { chosen, paths } => self.pcb_chosen(chosen, paths),
            ProjectDone::PcbFilesRead { setup: plate, result, notes } => {
                self.pcb_files_read(plate, result, notes)
            }
            ProjectDone::PcbSourceRead { setup: plate, operation, revision, result } => {
                self.pcb_source_read(plate, operation, revision, result)
            }
            ProjectDone::PcbConverted { setup: plate, operation, revision, result } => {
                self.pcb_converted(plate, operation, revision, result)
            }
            ProjectDone::PcbLinkedChecked { key, state } => self.pcb_linked_checked(key, state),
            ProjectDone::HeightMapRead { task, result } => self.height_map_read(task, result),
            ProjectDone::PartModelRead { setup: plate, asked, read } => {
                self.part_model_read(plate, asked, read)
            }
        }
    }

    /// Project work finished for a project since replaced: nothing of it reaches the project;
    /// its task ends as Cancelled, and a file dialog it asked is closed.
    pub(super) fn project_dropped(&mut self, done: ProjectDone) {
        match done {
            ProjectDone::ImportChosen { task, .. } => {
                self.state.workspace.file_dialog = false;
                self.finish_task(task, TaskStatus::Cancelled);
            }
            ProjectDone::ImportPlanned { task, .. } => self.finish_task(task, TaskStatus::Cancelled),
            ProjectDone::PcbChosen { .. } => self.state.workspace.file_dialog = false,
            ProjectDone::PartModelRead { asked, .. } => {
                if asked {
                    self.state.workspace.file_dialog = false;
                }
            }
            ProjectDone::HeightMapRead { task, .. } => {
                if self.state.height_map.reading == Some(task) {
                    self.state.height_map.reading = None;
                }
                self.finish_task(task, TaskStatus::Cancelled);
            }
            // The PCB state was reset when the session ended.
            ProjectDone::PcbFilesRead { .. }
            | ProjectDone::PcbSourceRead { .. }
            | ProjectDone::PcbConverted { .. }
            | ProjectDone::PcbLinkedChecked { .. } => {}
        }
    }

    /// Ends the project's session, before another project replaces it: what is under way for
    /// it stops or is forgotten, and its dialogs close. The PCB and Fusion status, the model
    /// library and the anchors read (checked against the session) stay.
    pub(super) fn end_project_session(&mut self) {
        self.session = self.session.next();
        let pcb = &mut self.state.pcb;
        if let Some(converting) = pcb.converting.take() {
            converting.abort.abort();
        }
        pcb.reading = false;
        pcb.error = None;
        pcb.failed.clear();
        pcb.reading_source = None;
        pcb.source_error = None;
        pcb.linked = None;
        pcb.seen = None;
        let import = &mut self.state.import;
        import.plan = None;
        import.answers.clear();
        import.problems.clear();
        import.error = None;
        import.target = ImportTarget::Setups;
        import.generation += 1;
        self.end_work(&Work::Import);
        self.state.height_map.reading = None;
        self.state.height_map.error = None;
        if matches!(self.state.shell.dialog, Some(Dialog::Import | Dialog::Pcb(_) | Dialog::PcbTool { .. })) {
            self.state.shell.dialog = None;
        }
    }
}
