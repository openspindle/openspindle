//! Importing NC programs: Import…, files dropped on
//! the window, and the import wizard. Files are read and planned off the UI thread; a plan with
//! nothing to ask is applied at once, else the wizard asks first, one question at a time, and
//! applies it with the answers as one undo step. A dropped project opens instead, as Open does.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::FileKind;
use openspindle_ports::ImportReason;
use openspindle_ports::ProgressReason;
use openspindle_ports::host::{FileFilter, ImportAnswer, ImportFile, ImportPlan, ImportTarget};

use crate::availability::fusion::command as fusion_command;

/// The NC programs Import… offers and a drop imports. Must equal the
/// formats' `FILE_KINDS.program` extensions, which the app cannot read.
pub const NC_PROGRAMS: FileKind =
    FileKind { name: "NC program", extensions: &["nc", "cnc", "gcode", "tap", "ngc"] };

/// A problem as a sentence: its file's name before the reason, unless it already starts with it
fn describe_problem(file: &str, reason: &str) -> String {
    let reason = reason.trim_end_matches('.');
    match reason.starts_with(file) {
        true => format!("{reason}."),
        false => format!("{file}: {reason}."),
    }
}

/// The lines of a notice, each once, in order.
fn distinct(lines: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    lines.into_iter().filter(|line| seen.insert(line.clone())).collect()
}

/// A message with what follows it, if anything.
fn said(message: String, then: Option<String>) -> String {
    match then {
        Some(then) => format!("{message} {then}"),
        None => message,
    }
}

/// Two texts as one, in order: either alone, or neither.
fn joined(first: Option<String>, then: Option<String>) -> Option<String> {
    match (first, then) {
        (Some(first), Some(then)) => Some(format!("{first} {then}")),
        (first, then) => first.or(then),
    }
}

impl Core {
    pub(super) fn import(&mut self, cmd: ImportCmd) {
        // The Fusion commands, as the Fusion rules allow them (`availability::fusion`).
        if let Some(available) = fusion_command(&self.state, &cmd)
            && !available.allowed
        {
            return self.refuse(available);
        }
        match cmd {
            ImportCmd::Files(None) => self.ask_import_files(),
            ImportCmd::Files(Some(paths)) => self.read_and_plan(paths),
            ImportCmd::Drop(paths) => self.take_dropped(paths),
            ImportCmd::Answer(answer) => self.answer_import(answer),
            ImportCmd::Apply => self.apply_import(),
            ImportCmd::Cancel => self.cancel_import(),
            ImportCmd::PartModel { setup: plate, path } => self.part_model(plate, path),
            ImportCmd::FusionPair { request_id, code } => self.pair_fusion(request_id, code),
            ImportCmd::FusionDismissPairing => self.dismiss_fusion_pairing(),
            ImportCmd::FusionRefresh => self.list_fusion_documents(),
            ImportCmd::FusionImportDocument(id) => self.send_fusion_document(id),
            ImportCmd::FusionDisconnect => {
                self.services.fusion.disconnect();
                let fusion = &mut self.state.fusion;
                fusion.documents = None;
                fusion.error = None;
            }
            ImportCmd::FusionUpdate { setup: plate, operation } => {
                self.update_from_fusion(vec![(plate, operation)])
            }
            ImportCmd::FusionSendOffered(id) => self.fusion_send_offered(id),
            ImportCmd::FusionSendConfirm(id)
                if self.state.fusion.fixture_send.as_ref().is_some_and(|flow| flow.request.id == id) =>
            {
                self.fusion_fixture_confirm(id)
            }
            ImportCmd::FusionSendConfirm(id) => self.fusion_send_confirm(id),
            ImportCmd::FusionSendDismiss(id) => self.end_fusion_send(&id),
        }
    }

    /// Import…: the NC programs a file dialog asks for.
    fn ask_import_files(&mut self) {
        let dialog = file_dialog(&self.state);
        if !dialog.allowed {
            return self.refuse(dialog);
        }
        let task = self.new_task("Import");
        self.state.workspace.file_dialog = true;
        self.start_work(Work::Import, ProgressReason::ChoosingPrograms);
        let dialogs = self.services.dialogs.clone();
        let post = self.project_post();
        self.spawn(async move {
            let filter = FileFilter::new(NC_PROGRAMS.name, NC_PROGRAMS.extensions);
            let paths = dialogs.open_files("Import".to_owned(), filter).await;
            post.post(ProjectDone::ImportChosen { task, paths }).await;
        });
    }

    pub(super) fn import_chosen(&mut self, task: TaskId, paths: Vec<PathBuf>) {
        self.state.workspace.file_dialog = false;
        if paths.is_empty() {
            self.end_work(&Work::Import);
            return self.finish_task(task, TaskStatus::Cancelled);
        }
        self.finish_task(task, TaskStatus::Succeeded);
        self.read_and_plan(paths);
    }

    /// Files dropped on the window: a project opens as Open opens it (refused while a project is
    /// opened or saved or a file dialog is open, then the unsaved-changes check); anything else
    /// is imported, so a file that cannot be used is said, never silently left out.
    fn take_dropped(&mut self, paths: Vec<PathBuf>) {
        let kind = self.state.workspace.project_kind;
        let is_project = |path: &PathBuf| {
            path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| {
                kind.extensions.iter().any(|known| known.eq_ignore_ascii_case(extension))
            })
        };
        let projects: Vec<&PathBuf> = paths.iter().filter(|path| is_project(path)).collect();
        match (projects.as_slice(), paths.len()) {
            ([], _) => self.read_and_plan(paths),
            ([project], 1) => {
                let path = (*project).clone();
                self.project(ProjectCmd::Open(Some(path)));
            }
            _ => self.refuse_with(ImportReason::OneAtATime { kind: kind.name.to_owned() }),
        }
    }

    /// Reads `paths` and plans importing them into setups.
    fn read_and_plan(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let doing = match paths.as_slice() {
            [path] => ProgressReason::Reading {
                name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            },
            _ => ProgressReason::ReadingCount { count: paths.len() },
        };
        self.start_work(Work::Import, doing);
        let files = self.services.files.clone();
        let fusion = self.services.fusion.clone();
        self.start_plan(ImportTarget::Setups, move || async move {
            let mut read = Vec::new();
            let mut unread = Vec::new();
            for path in paths {
                let name = path
                    .file_name()
                    .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
                match files.read(path.clone()).await {
                    // With the sidecar OpenSpindle's Fusion post wrote for it, when there is one.
                    Ok(bytes) => {
                        let sidecar = fusion.sidecar(path).await;
                        read.push(ImportFile { name, bytes, fusion: None, model: None, sidecar });
                    }
                    Err(error) => unread.push(describe_problem(&name, &error.to_string())),
                }
            }
            Ok((read, unread))
        });
    }

    /// Plans an import into `target` of the files `read` gives (with the problems reading
    /// them), off the UI thread; the plan comes back to [`Core::import_planned`].
    pub(super) fn start_plan<F, Fut>(&mut self, target: ImportTarget, read: F)
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(Vec<ImportFile>, Vec<String>), String>> + Send + 'static,
    {
        let import = &mut self.state.import;
        import.generation += 1;
        import.error = None;
        let generation = import.generation;
        if !self.state.work.is(&Work::Import) {
            self.start_work(Work::Import, ProgressReason::ReadingPrograms);
        }
        let task = self.new_task("Import");
        let planner = self.services.import.clone();
        let doc = self.state.workspace.doc.clone();
        let models = self.library_models();
        let post = self.project_post();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = match read().await {
                Ok((files, unread)) => match files.is_empty() {
                    true => Ok((None, unread)),
                    false => {
                        let planning = Box::new(move |core: &mut Core| {
                            if core.state.import.generation == generation {
                                core.state.work.doing(&Work::Import, ProgressReason::PlanningImport);
                            }
                        });
                        inbox.post(Event::Done(planning)).await;
                        planner
                            .plan(doc, models, files, target.clone())
                            .await
                            .map(|plan| (Some(plan), unread))
                            .map_err(|error| error.to_string())
                    }
                },
                Err(error) => Err(error),
            };
            post.post(ProjectDone::ImportPlanned { generation, task, target, result }).await;
        });
    }

    /// A plan came: applied at once when it asks nothing, else the wizard asks first, in place
    /// of any dialog open. A plan for an earlier import is dropped.
    #[allow(clippy::type_complexity)]
    pub(super) fn import_planned(
        &mut self,
        generation: u64,
        task: TaskId,
        target: ImportTarget,
        result: Result<(Option<ImportPlan>, Vec<String>), String>,
    ) {
        if generation != self.state.import.generation {
            return self.finish_task(task, TaskStatus::Cancelled);
        }
        let (plan, unread) = match result {
            Ok(planned) => planned,
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.clone().into()));
                return self.import_failed(error);
            }
        };
        self.finish_task(task, TaskStatus::Succeeded);
        let Some(plan) = plan else {
            return match unread.is_empty() {
                true => self.import_ended(),
                false => self.import_failed(distinct(unread).join(" ")),
            };
        };
        if plan.questions.is_empty() {
            self.import_ended();
            return self.carry_out(&plan, &[], unread);
        }
        self.end_work(&Work::Import);
        let answers = plan
            .questions
            .iter()
            .filter_map(|question| {
                let option =
                    question.default.clone().or_else(|| question.options.first().map(|o| o.id.clone()))?;
                Some(ImportAnswer { question: question.id.clone(), option })
            })
            .collect();
        let import = &mut self.state.import;
        import.plan = Some(plan);
        import.target = target;
        import.answers = answers;
        import.problems = unread;
        self.state.shell.dialog = Some(Dialog::Import);
    }

    /// Opens the Import dialog when no dialog is open: it waits for the import there, then asks
    /// its questions or closes once it is applied.
    pub(super) fn show_import(&mut self) {
        if self.state.shell.dialog.is_none() {
            self.state.import.error = None;
            self.state.shell.dialog = Some(Dialog::Import);
        }
    }

    /// The import ended with nothing to ask: the dialog that waited for it closes.
    fn import_ended(&mut self) {
        self.end_work(&Work::Import);
        if self.state.shell.dialog == Some(Dialog::Import) {
            self.state.shell.dialog = None;
        }
    }

    /// The import failed for `error`: said in the Import dialog that waited for it, else as a
    /// notice.
    pub(super) fn import_failed(&mut self, error: impl Into<Reason>) {
        let error = error.into();
        self.end_work(&Work::Import);
        match self.state.shell.dialog {
            Some(Dialog::Import) => self.state.import.error = Some(error),
            _ => self.notice(NoticeLevel::Error, error),
        }
    }

    fn answer_import(&mut self, answer: ImportAnswer) {
        let Some(plan) = &self.state.import.plan else {
            return self.refuse_with(ImportReason::NoneWaitingAnswer);
        };
        let Some(question) = plan.questions.iter().find(|question| question.id == answer.question) else {
            return self.refuse_with(ImportReason::DoesNotAsk);
        };
        if !question.options.iter().any(|option| option.id == answer.option) {
            return self.refuse_with(ImportReason::NotAChoice);
        }
        let answers = &mut self.state.import.answers;
        match answers.iter_mut().find(|known| known.question == answer.question) {
            Some(known) => *known = answer,
            None => answers.push(answer),
        }
    }

    fn apply_import(&mut self) {
        let Some(plan) = self.state.import.plan.take() else {
            return self.refuse_with(ImportReason::NoneWaiting);
        };
        let import = &mut self.state.import;
        import.target = ImportTarget::Setups;
        let answers = std::mem::take(&mut import.answers);
        let unread = std::mem::take(&mut import.problems);
        if self.state.shell.dialog == Some(Dialog::Import) {
            self.state.shell.dialog = None;
        }
        self.carry_out(&plan, &answers, unread);
    }

    /// Cancel: the plan waiting, or the import under way, is given up; what it still reads comes
    /// back to nothing.
    fn cancel_import(&mut self) {
        if self.state.work.is(&Work::Import) {
            self.state.import.generation += 1;
            self.end_work(&Work::Import);
        }
        let import = &mut self.state.import;
        import.error = None;
        import.plan = None;
        import.answers.clear();
        import.problems.clear();
        import.target = ImportTarget::Setups;
        if self.state.shell.dialog == Some(Dialog::Import) {
            self.state.shell.dialog = None;
        }
    }

    /// Applies `plan` with `answers` as one undo step, selects the setup it went to, and says
    /// what it added or updated, with what it left out. A refusal (such as the 100-operation
    /// limit) adds nothing, and is said with what it would have left out.
    /// The catalog tools a setup now uses that the project's library lacks (an import bound them,
    /// as their product ID said) join the library.
    fn catalog_tools_used(&mut self) {
        let outline = &self.state.workspace.outline;
        let mut added: Vec<openspindle_ports::Tool> = Vec::new();
        for id in
            outline.setups.iter().flat_map(|plate| plate.tools.iter().filter_map(|entry| entry.tool.as_ref()))
        {
            if outline.tools.iter().any(|tool| &tool.id == id) || added.iter().any(|tool| &tool.id == id) {
                continue;
            }
            let catalog = self.state.tools.catalogs.iter().flat_map(|catalog| catalog.tools.iter());
            if let Some(tool) = catalog.into_iter().find(|tool| &tool.id == id) {
                added.push(tool.clone());
            }
        }
        if added.is_empty() {
            return;
        }
        let mut tools = outline.tools.clone();
        tools.extend(added);
        self.edit(Edit::LibraryTools { tools, default_tool: None });
    }

    fn carry_out(&mut self, plan: &ImportPlan, answers: &[ImportAnswer], unread: Vec<String>) {
        let unread = (!unread.is_empty()).then(|| distinct(unread).join(" "));
        let applied = match self.services.import.apply(&self.state.workspace.doc, plan, answers) {
            Ok(applied) => applied,
            Err(error) => return self.notice(NoticeLevel::Error, said(error.to_string(), unread)),
        };
        let problems = joined(unread, applied.problems);
        let mut edits = applied.edits;
        if !edits.is_empty() {
            let edit = match edits.len() {
                1 => edits.remove(0),
                _ => Edit::Batch { edits },
            };
            if let Err(reason) = self.try_edit(edit) {
                return self.notice_with(NoticeLevel::Error, reason, |notice| {
                    notice.description = problems.map(Reason::from)
                });
            }
            self.catalog_tools_used();
            if let Some(plate) = applied.select
                && self.state.workspace.outline.selected.as_ref() != Some(&plate)
            {
                self.edit(Edit::SelectSetup(Some(plate)));
                self.state.prepare.selection.clear();
            }
            // A setup sent from Fusion goes on to be saved and linked.
            self.fusion_send_imported();
        }
        match (applied.success, problems) {
            (Some(success), problems) => self.notice_with(NoticeLevel::Success, success, |notice| {
                notice.description = problems.map(Reason::from)
            }),
            (None, Some(problems)) => self.notice(NoticeLevel::Error, problems),
            (None, None) => {}
        }
    }
}
