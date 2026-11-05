//! PCB: Gerber and drill files read, and KiCad boards plotted, into pending operations, their
//! programs generated through pcb2gcode off the UI thread, linked files read again, and
//! pcb2gcode's setting. Generating never sends anything to the machine.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::session::PcbChosen;
use super::*;
use crate::availability::pcb::{pcb_command, pcb_edit, pcb_editing};
use crate::state::LinkedFile;
use openspindle_ports::host::{
    FileFilter, KicadPlot, LinkedStatus, PcbFailure, PcbRequest, PcbResult, PcbState, PcbStatus,
};
use openspindle_ports::{
    BoxFuture, FileLink, FilesPort, HostError, KicadPort, OperationId, PcbChange, PcbOutline, PcbReason,
    PcbSource,
};

/// How long after the last change of an operation its program is generated again.
const DEBOUNCE: Duration = Duration::from_millis(450);

/// The files the PCB dialog and Replace file offer: Gerber and Excellon drill files.
const EXTENSIONS: [&str; 11] = ["gbr", "ger", "gtl", "gbl", "gts", "gbs", "gko", "gm1", "drl", "xln", "txt"];

/// The KiCad files Import from KiCad offers: a board, or the project it belongs to.
const KICAD: [&str; 2] = ["kicad_pcb", "kicad_pro"];

/// A warning is shown as a notice of at most this many characters.
const WARNING_LENGTH: usize = 500;

impl Core {
    /// A PCB command, as the PCB rules allow it (`availability::pcb`), from the user or a file
    /// dialog's answer.
    pub(super) fn pcb(&mut self, cmd: PcbCmd) {
        let available = pcb_command(&self.state, &cmd);
        if !available.allowed {
            return self.refuse(available);
        }
        match cmd {
            PcbCmd::Files { setup: plate, paths } => self.pcb_files(plate, paths),
            PcbCmd::Kicad { setup: plate } => {
                let filter = FileFilter::new("KiCad boards", &KICAD);
                self.pcb_ask_files("Choose a KiCad board", filter, PcbChosen::Files { setup: plate })
            }
            PcbCmd::Convert => self.pcb_convert_now(),
            PcbCmd::Cancel => self.pcb_cancel(),
            PcbCmd::SetExecutable(executable) => self.pcb_set_executable(executable),
            PcbCmd::CheckAgain => self.pcb_check(),
            PcbCmd::ChooseExecutable => self.pcb_choose_executable(),
            PcbCmd::Replace { setup: plate, operation, path } => self.pcb_replace(plate, operation, path),
            PcbCmd::UpdateLinked { setup: plate, operation } => self.pcb_update_linked(plate, operation),
            PcbCmd::ChooseTool { setup: plate, operation } => {
                if self.pcb_outline(&plate, &operation).is_none() {
                    return self.refuse_with(PcbReason::OperationGone);
                }
                self.state.shell.dialog = Some(Dialog::PcbTool { setup: plate, operation });
            }
        }
    }

    /// The PCB operation's outline, when the project still has it.
    fn pcb_outline(&self, plate: &SetupId, operation: &OperationId) -> Option<&PcbOutline> {
        let plate = self.state.workspace.outline.setup(plate)?;
        plate.operations.iter().find(|candidate| &candidate.id == operation)?.pcb.as_ref()
    }

    fn pcb_revision(&self, plate: &SetupId, operation: &OperationId) -> Option<i64> {
        let plate = self.state.workspace.outline.setup(plate)?;
        Some(plate.operations.iter().find(|candidate| &candidate.id == operation)?.revision)
    }

    /// The selected PCB operation: the first operation selected on the selected setup.
    fn selected_pcb(&self) -> Option<(SetupId, OperationId)> {
        let outline = &self.state.workspace.outline;
        let plate = outline.selected_setup()?;
        self.state.prepare.selection.iter().find_map(|item| match item {
            ItemRef::Operation { setup: id, operation } if id == &plate.id => plate
                .operations
                .iter()
                .find(|candidate| &candidate.id == operation && candidate.pcb.is_some())
                .map(|_| (id.clone(), operation.clone())),
            _ => None,
        })
    }

    /// A file dialog for the project's PCB operations, refused as [`file_dialog`] says; its
    /// answer comes back to [`Core::pcb_chosen`] for what it was `chosen` for.
    fn pcb_ask_files(&mut self, title: &str, filter: FileFilter, chosen: PcbChosen) {
        let dialog = file_dialog(&self.state);
        if !dialog.allowed {
            return self.refuse(dialog);
        }
        self.state.workspace.file_dialog = true;
        let dialogs = self.services.dialogs.clone();
        let post = self.project_post();
        let title = title.to_owned();
        self.spawn(async move {
            let paths = dialogs.open_files(title, filter).await;
            post.post(ProjectDone::PcbChosen { chosen, paths }).await;
        });
    }

    /// A PCB file dialog closed: the files chosen go on as the command that asked for them.
    pub(super) fn pcb_chosen(&mut self, chosen: PcbChosen, paths: Vec<PathBuf>) {
        self.state.workspace.file_dialog = false;
        if paths.is_empty() {
            return;
        }
        match chosen {
            PcbChosen::Files { setup: plate } => self.pcb(PcbCmd::Files { setup: plate, paths: Some(paths) }),
            PcbChosen::Replace { setup: plate, operation } => {
                let path = paths.into_iter().next();
                self.pcb(PcbCmd::Replace { setup: plate, operation, path })
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The PCB dialog

    fn pcb_files(&mut self, plate: Option<SetupId>, paths: Option<Vec<PathBuf>>) {
        let Some(paths) = paths else {
            let filter = FileFilter::new("Gerber and drill files", &EXTENSIONS);
            return self.pcb_ask_files("Choose PCB source files", filter, PcbChosen::Files { setup: plate });
        };
        if paths.is_empty() {
            return;
        }
        self.state.pcb.reading = true;
        self.state.pcb.error = None;
        let files = self.services.files.clone();
        let kicad = self.services.kicad.clone();
        let post = self.project_post();
        self.spawn(async move {
            let mut read = Vec::new();
            let mut notes = Vec::new();
            let mut problem = None;
            for path in paths {
                let sources = match is_kicad(&path) {
                    true => plot_board(kicad.as_ref(), path).await.map(|plot| {
                        notes.extend(plot.notes);
                        plot.files
                    }),
                    false => read_source(files.as_ref(), path)
                        .await
                        .map(|source| vec![source])
                        .map_err(|error| error.to_string().into()),
                };
                match sources {
                    Ok(sources) => read.extend(sources),
                    Err(error) => {
                        problem = Some(error);
                        break;
                    }
                }
            }
            let result = match problem {
                Some(problem) => Err(problem),
                None => Ok(read),
            };
            post.post(ProjectDone::PcbFilesRead { setup: plate, result, notes }).await;
        });
    }

    /// The dialog's files were read: each recognised one becomes a pending operation, and the first
    /// is selected. What plotting a KiCad board noted is shown once they are added.
    pub(super) fn pcb_files_read(
        &mut self,
        plate: Option<SetupId>,
        result: Result<Vec<PcbSource>, Reason>,
        notes: Vec<String>,
    ) {
        self.state.pcb.reading = false;
        let files = match result {
            Ok(files) => files,
            Err(problem) => {
                self.state.pcb.error = Some(problem);
                return;
            }
        };
        // A job started while they were read: the dialog says why they were not added.
        let editing = pcb_editing(&self.state);
        if let Some(reason) = editing.reason.filter(|_| !editing.allowed) {
            self.state.pcb.error = Some(reason);
            return;
        }
        let edit = Edit::PcbAdd { setup: plate, files };
        // The dialog says why its files were not added.
        if let Err(refusal) = self.services.workspace.apply(&self.state.workspace.doc, &edit) {
            self.state.pcb.error = Some(refusal.reason);
            return;
        }
        let before: HashSet<OperationId> = self
            .state
            .workspace
            .outline
            .setups
            .iter()
            .flat_map(|plate| plate.operations.iter().map(|operation| operation.id.clone()))
            .collect();
        self.edit(edit);
        for note in notes {
            self.notice(NoticeLevel::Warning, note);
        }
        let outline = self.state.workspace.outline.clone();
        let added = outline.setups.iter().find_map(|plate| {
            plate
                .operations
                .iter()
                .find(|operation| !before.contains(&operation.id))
                .map(|operation| (plate.id.clone(), operation.id.clone()))
        });
        if let Some((plate, operation)) = added {
            if outline.selected.as_ref() != Some(&plate) {
                self.edit(Edit::SelectSetup(Some(plate.clone())));
            }
            self.state.prepare.selection = vec![ItemRef::Operation { setup: plate, operation }];
            if matches!(self.state.shell.dialog, Some(Dialog::Pcb(_))) {
                self.state.shell.dialog = None;
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The operation's file

    fn pcb_replace(&mut self, plate: SetupId, operation: OperationId, path: Option<PathBuf>) {
        let Some(revision) = self.pcb_revision(&plate, &operation) else {
            return self.refuse_with(PcbReason::OperationGone);
        };
        let Some(path) = path else {
            let filter = FileFilter::new("Gerber and drill files", &EXTENSIONS);
            return self.pcb_ask_files(
                "Replace file",
                filter,
                PcbChosen::Replace { setup: plate, operation },
            );
        };
        self.pcb_read_source(
            plate,
            operation,
            revision,
            read_source_boxed(self.services.files.clone(), path),
        );
    }

    fn pcb_update_linked(&mut self, plate: SetupId, operation: OperationId) {
        let (Some(revision), Some(link)) = (
            self.pcb_revision(&plate, &operation),
            self.pcb_outline(&plate, &operation).and_then(|pcb| pcb.link.clone()),
        ) else {
            return self.refuse_with(PcbReason::NotLinked);
        };
        let files = self.services.files.clone();
        let read = Box::pin(async move {
            let read = files.read_linked(link.path.clone()).await.map_err(|error| error.to_string())?;
            Ok(PcbSource {
                name: read.name,
                bytes: read.bytes,
                link: Some(FileLink { path: link.path, modified_at: read.modified_at }),
            })
        });
        self.pcb_read_source(plate, operation, revision, read);
    }

    /// Reads a file into the operation in place of its own, against the revision it was asked at.
    fn pcb_read_source(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        read: BoxFuture<'static, Result<PcbSource, String>>,
    ) {
        self.state.pcb.reading_source = Some(operation.clone());
        self.state.pcb.source_error = None;
        let post = self.project_post();
        self.spawn(async move {
            let result = read.await;
            post.post(ProjectDone::PcbSourceRead { setup: plate, operation, revision, result }).await;
        });
    }

    /// The operation's file was read again: it takes the file, unless it changed since.
    pub(super) fn pcb_source_read(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        result: Result<PcbSource, String>,
    ) {
        self.state.pcb.reading_source = None;
        let refused = match result {
            Ok(file) => self.pcb_set_file(plate, operation.clone(), revision, file),
            Err(problem) => Some(problem.into()),
        };
        self.state.pcb.source_error = refused.map(|problem| (operation, problem));
    }

    /// The operation takes `file` at `revision`, as the operation allows a change now (a job
    /// may have started meanwhile); why not when it does not.
    fn pcb_set_file(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        file: PcbSource,
    ) -> Option<Reason> {
        let edit = Edit::PcbSet {
            setup: plate,
            operation,
            change: PcbChange::File(file),
            expected_revision: Some(revision),
        };
        let allowed = pcb_edit(&self.state, &edit).unwrap_or_else(Availability::allowed);
        if !allowed.allowed {
            return allowed.reason;
        }
        if let Err(refusal) = self.services.workspace.apply(&self.state.workspace.doc, &edit) {
            return Some(refusal.reason);
        }
        self.edit(edit);
        None
    }

    // -----------------------------------------------------------------------------------------
    // Generating

    /// Follows the project: starts generating the PCB operations whose program is not of their
    /// recipe, one at a time, after a pause; stops a conversion whose operation changed; checks
    /// the selected operation's linked file; and reads pcb2gcode's status once it is needed.
    pub(super) fn pcb_follow(&mut self) {
        let outline = self.state.workspace.outline.clone();
        let needed = matches!(self.state.shell.dialog, Some(Dialog::Settings));
        if self.state.pcb.seen.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, &outline)) {
            if needed {
                self.pcb_need_status();
            }
            return;
        }
        self.state.pcb.seen = Some(outline.clone());
        let pcb_operations =
            outline.setups.iter().flat_map(|plate| plate.operations.iter().map(move |op| (plate, op)));
        let has_pcb = pcb_operations.clone().any(|(_, operation)| operation.pcb.is_some());
        if needed || has_pcb {
            self.pcb_need_status();
        }
        // A conversion whose operation changed or went stops; what changed is generated anew.
        if let Some(converting) = &self.state.pcb.converting {
            let revision = self.pcb_revision(&converting.setup, &converting.operation);
            if revision != Some(converting.revision) {
                converting.abort.abort();
                self.state.pcb.converting = None;
            }
        }
        // Failures are kept for the revision they failed at.
        self.state.pcb.failed.retain(|operation, (revision, _)| {
            pcb_operations
                .clone()
                .any(|(_, candidate)| &candidate.id == operation && candidate.revision == *revision)
        });
        self.pcb_check_linked();
        let ready = self.state.pcb.status.as_ref().is_some_and(|status| status.state == PcbState::Ready);
        if !ready || self.state.pcb.converting.is_some() || self.state.machine.snapshot.job_active() {
            return;
        }
        let next = pcb_operations.clone().find_map(|(plate, operation)| {
            let request = operation.pcb.as_ref()?.request.clone()?;
            (!self.state.pcb.failed.contains_key(&operation.id))
                .then(|| (plate.id.clone(), operation.id.clone(), operation.revision, request))
        });
        if let Some((plate, operation, revision, request)) = next {
            self.pcb_start(plate, operation, revision, request, DEBOUNCE);
        }
    }

    fn pcb_start(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        request: PcbRequest,
        wait: Duration,
    ) {
        let port = self.services.pcb.clone();
        let post = self.project_post();
        let (at_plate, at_operation) = (plate.clone(), operation.clone());
        let task = self.spawn(async move {
            tokio::time::sleep(wait).await;
            let result = port.convert(request).await;
            let done =
                ProjectDone::PcbConverted { setup: at_plate, operation: at_operation, revision, result };
            post.post(done).await;
        });
        self.state.pcb.start_converting(plate, operation, revision, task.abort_handle());
    }

    /// A conversion finished: its program is saved with the recipe it was made from, or the
    /// operation keeps why it failed until it changes.
    pub(super) fn pcb_converted(
        &mut self,
        plate: SetupId,
        operation: OperationId,
        revision: i64,
        result: Result<PcbResult, PcbFailure>,
    ) {
        let current =
            self.state.pcb.converting.as_ref().is_some_and(|converting| {
                converting.operation == operation && converting.revision == revision
            });
        if !current {
            return;
        }
        self.state.pcb.converting = None;
        // Look again for what else needs generating.
        self.state.pcb.seen = None;
        // What is saved on the operation: its program, or why the converter refused it for good
        // (a program of several tool slots). Anything else is shown until the operation changes.
        let (saved, warnings) = match result {
            Ok(PcbResult { programs, warnings, .. }) => match <[_; 1]>::try_from(programs) {
                Ok([program]) => (Ok(program.nc), warnings),
                Err(_) => {
                    return self.pcb_failed(operation, revision, PcbReason::ExactlyOne);
                }
            },
            Err(PcbFailure::Cancelled) => return,
            Err(PcbFailure::Input { message, slots }) if !slots.is_empty() => (Err(message), Vec::new()),
            Err(PcbFailure::Unavailable(message)) => {
                // The setup alert says why; nothing is generated until a check finds it ready.
                let executable = match &self.state.pcb.status {
                    Some(status) => status.executable.clone(),
                    None => self.services.pcb.executable(),
                };
                self.state.pcb.status = Some(PcbStatus { executable, state: PcbState::SetupNeeded, message });
                return;
            }
            Err(PcbFailure::Parameter(issue)) => return self.pcb_failed(operation, revision, issue),
            Err(failure @ (PcbFailure::Input { .. } | PcbFailure::Failed(_))) => {
                return self.pcb_failed(operation, revision, failure.to_string());
            }
        };
        let edit = Edit::PcbGenerated {
            setup: plate.clone(),
            operation: operation.clone(),
            expected_revision: revision,
            result: saved,
        };
        if let Err(refusal) = self.services.workspace.apply(&self.state.workspace.doc, &edit) {
            // Changed meanwhile: the operation is generated again as it is now.
            log::debug!("a PCB program was not saved: {:?}", refusal.reason);
            return;
        }
        self.edit(edit);
        let text = warnings
            .iter()
            .map(|warning| warning.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|warning| !warning.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !text.is_empty() {
            let name = self
                .state
                .workspace
                .outline
                .setup(&plate)
                .and_then(|plate| plate.operations.iter().find(|candidate| candidate.id == operation))
                .map(|operation| operation.name.clone())
                .unwrap_or_default();
            self.notice(NoticeLevel::Warning, clip(&format!("{name} updated. {text}"), WARNING_LENGTH));
        }
    }

    /// The operation's conversion failed at `revision`: the editor says why, with Retry, until
    /// the operation changes.
    fn pcb_failed(&mut self, operation: OperationId, revision: i64, problem: impl Into<Reason>) {
        self.state.pcb.failed.insert(operation, (revision, problem.into()));
    }

    /// Generates the selected PCB operation now: a refused generation is cleared first, a
    /// failed one is tried again.
    fn pcb_convert_now(&mut self) {
        let Some((plate, operation)) = self.selected_pcb() else {
            return self.refuse_with(PcbReason::SelectOperation);
        };
        self.state.pcb.failed.remove(&operation);
        let refused = self.pcb_outline(&plate, &operation).is_some_and(|pcb| pcb.generation_error.is_some());
        if refused {
            let revision = self.pcb_revision(&plate, &operation);
            self.edit(Edit::PcbSet {
                setup: plate.clone(),
                operation: operation.clone(),
                change: PcbChange::Retry,
                expected_revision: revision,
            });
        }
        if let Some(converting) = self.state.pcb.converting.take() {
            converting.abort.abort();
        }
        let request = self.pcb_outline(&plate, &operation).and_then(|pcb| pcb.request.clone());
        let revision = self.pcb_revision(&plate, &operation);
        self.state.pcb.seen = Some(self.state.workspace.outline.clone());
        match (request, revision) {
            (Some(request), Some(revision)) => {
                self.pcb_start(plate, operation, revision, request, Duration::ZERO)
            }
            // Nothing to generate yet (or it is up to date): the next change is followed as usual.
            _ => self.state.pcb.seen = None,
        }
    }

    fn pcb_cancel(&mut self) {
        let Some(converting) = self.state.pcb.converting.take() else { return };
        converting.abort.abort();
        self.state
            .pcb
            .failed
            .insert(converting.operation, (converting.revision, PcbReason::UpdateCancelled.into()));
    }

    // -----------------------------------------------------------------------------------------
    // Linked files

    /// Checks the selected operation's linked file once for each kept copy.
    fn pcb_check_linked(&mut self) {
        let selected = self.selected_pcb();
        let link = selected.as_ref().and_then(|(plate, operation)| {
            let pcb = self.pcb_outline(plate, operation)?;
            Some((operation.clone(), pcb.link.clone()?.path, pcb.sha256.clone()))
        });
        let Some(key) = link else {
            self.state.pcb.linked = None;
            return;
        };
        if self.state.pcb.linked.as_ref().is_some_and(|(checked, _)| checked == &key) {
            return;
        }
        self.state.pcb.linked = Some((key.clone(), LinkedFile::Checking));
        let files = self.services.files.clone();
        let post = self.project_post();
        self.spawn(async move {
            let status = files.linked_status(key.1.clone()).await;
            let state = match status {
                LinkedStatus::Found { sha256, .. } if sha256 == key.2 => LinkedFile::Current,
                LinkedStatus::Found { modified_at, .. } => LinkedFile::Changed(modified_at),
                LinkedStatus::Missing => LinkedFile::Missing,
                LinkedStatus::Unreadable { reason } => LinkedFile::Unreadable(reason),
            };
            post.post(ProjectDone::PcbLinkedChecked { key, state }).await;
        });
    }

    /// A linked file was checked: kept while the selected operation's file is still the one
    /// checked.
    pub(super) fn pcb_linked_checked(&mut self, key: (OperationId, PathBuf, String), state: LinkedFile) {
        if self.state.pcb.linked.as_ref().is_some_and(|(checked, _)| checked == &key) {
            self.state.pcb.linked = Some((key, state));
        }
    }

    // -----------------------------------------------------------------------------------------
    // pcb2gcode

    /// Reads pcb2gcode's status the first time it is needed.
    fn pcb_need_status(&mut self) {
        if self.state.pcb.status.is_none() && !self.state.pcb.checking {
            self.pcb_check();
        }
    }

    fn pcb_check(&mut self) {
        if self.state.pcb.checking {
            return;
        }
        self.state.pcb.checking = true;
        self.state.pcb.settings_error = None;
        let port = self.services.pcb.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let status = port.status().await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.pcb_status(Ok(status))))).await;
        });
    }

    fn pcb_status(&mut self, status: Result<PcbStatus, HostError>) {
        self.state.pcb.checking = false;
        match status {
            Ok(status) => {
                self.state.pcb.status = Some(status);
                // Ready now: what waited for pcb2gcode is generated.
                self.state.pcb.failed.clear();
                self.state.pcb.seen = None;
            }
            Err(error) => self.state.pcb.settings_error = Some(error.to_string()),
        }
    }

    fn pcb_set_executable(&mut self, executable: Option<String>) {
        self.state.pcb.checking = true;
        self.state.pcb.settings_error = None;
        let port = self.services.pcb.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let status = port.set_executable(executable).await;
            inbox.post(Event::Done(Box::new(move |core: &mut Core| core.pcb_status(status)))).await;
        });
    }

    /// pcb2gcode's file dialog: the app's setting, not the project's.
    fn pcb_choose_executable(&mut self) {
        let dialog = file_dialog(&self.state);
        if !dialog.allowed {
            return self.refuse(dialog);
        }
        self.state.workspace.file_dialog = true;
        let dialogs = self.services.dialogs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let paths = dialogs.open_files("Choose pcb2gcode".to_owned(), FileFilter::any()).await;
            inbox
                .post(Event::Done(Box::new(move |core: &mut Core| {
                    core.state.workspace.file_dialog = false;
                    if let Some(path) = paths.into_iter().next() {
                        core.pcb(PcbCmd::SetExecutable(Some(path.to_string_lossy().into_owned())));
                    }
                })))
                .await;
        });
    }
}

/// `text`, cut to `length` characters with an ellipsis when it is longer.
fn clip(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(length.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}

/// A file as the PCB operation keeps it, linked to where it was read from.
async fn read_source(files: &dyn FilesPort, path: PathBuf) -> Result<PcbSource, HostError> {
    let bytes = files.read(path.clone()).await?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let link = match files.linked_status(path.clone()).await {
        LinkedStatus::Found { modified_at, .. } => Some(FileLink { path, modified_at }),
        LinkedStatus::Missing | LinkedStatus::Unreadable { .. } => None,
    };
    Ok(PcbSource { name, bytes, link })
}

/// Whether the file is a KiCad board, or the project of one, which is plotted rather than read.
fn is_kicad(path: &std::path::Path) -> bool {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    extension.is_some_and(|extension| KICAD.contains(&extension.as_str()))
}

/// A KiCad board plotted to its Gerber and drill files; why not, in words for the PCB dialog.
async fn plot_board(kicad: &dyn KicadPort, board: PathBuf) -> Result<KicadPlot, Reason> {
    let name = board.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    kicad.plot(board).await.map_err(|error| match error {
        HostError::Format(problem) => PcbReason::KicadPlot { name, problem }.into(),
        error => error.to_string().into(),
    })
}

fn read_source_boxed(
    files: Arc<dyn FilesPort>,
    path: PathBuf,
) -> BoxFuture<'static, Result<PcbSource, String>> {
    Box::pin(async move { read_source(files.as_ref(), path).await.map_err(|error| error.to_string()) })
}
