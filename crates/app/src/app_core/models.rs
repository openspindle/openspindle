//! The models store (P25, features/models): listing it at start and when the Models dialog opens,
//! adding STEP files one after another, tagging a model with what it is for, and removing a model
//! once the user confirmed it. STEP files wait for their tessellation.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::ModelCmd;

use openspindle_ports::composition::{Category, MeshSource, Model, ModelEdit, NodePath};
use openspindle_ports::host::{
    FileFilter, ModelAssetInfo, ModelFormat, ModelInfo, NewModel, STEP_EXTENSIONS,
};
use openspindle_ports::{FilesPort, LibraryReason, ModelsPort, PartModel, ProgressReason, ProjectReason};

/// What adding files ended with: the failures, one line per file.
type Added = Vec<Reason>;

impl Core {
    /// A command of the Models library.
    pub(super) fn model(&mut self, cmd: ModelCmd) {
        match cmd {
            ModelCmd::Add(path) => self.add_model(path),
            ModelCmd::Remove(id) => self.remove_model(id),
            ModelCmd::Tag { id, category, on } => self.tag_model(id, category, on),
            ModelCmd::Filter(filter) => self.state.model_library.filter = filter,
            ModelCmd::Copy(id) => self.copy_model(id),
            ModelCmd::Edit { model, edit } => self.edit_model(&model, &edit),
            ModelCmd::Mesh { model, node, path } => self.model_mesh(model, node, path),
        }
    }

    /// The user's own model `id` as the library lists it, to change; refused for one that comes
    /// with the app or is gone.
    fn own_model(&mut self, id: &str) -> Option<Model> {
        let listed = self.state.model_library.list.iter().flatten().find(|model| model.id == id);
        match listed {
            None => {
                self.refuse_with(ProjectReason::LibraryModelGone);
                None
            }
            Some(listed) if listed.bundled => {
                self.refuse_with(LibraryReason::ReadOnlyModel);
                None
            }
            Some(listed) => Some(listed.model.clone()),
        }
    }

    /// Changes the user's own model `id` by `edit`, and keeps it.
    /// Changes the user's own model `id` by `edit` and keeps it: one undo step, which keeps the
    /// model as it was again.
    fn edit_model(&mut self, id: &str, edit: &ModelEdit) {
        let Some(model) = self.own_model(id) else { return };
        let next = match model.apply(edit) {
            Ok(next) => next,
            Err(refusal) => return self.refuse_with(refusal.to_string()),
        };
        if next == model {
            return;
        }
        let mut before = self.state.workspace.libraries.as_ref().clone();
        before.models.insert(id.to_owned(), Arc::new(model));
        let mut after = before.clone();
        after.models.insert(id.to_owned(), Arc::new(next.clone()));
        let label = Command::Model(ModelCmd::Edit { model: id.to_owned(), edit: Box::new(edit.clone()) });
        self.record_libraries(label.spec().label, merge_key(id, edit), before, after);
        self.put_model(next, false);
    }

    /// Lists the library and its meshes (at start, on opening the dialog, and after each change).
    pub(super) fn list_models(&mut self) {
        self.start_work(Work::ListModels, ProgressReason::ReadingModels);
        let models = self.services.models.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = match models.list().await {
                Ok(list) => models.meshes().await.map(|meshes| (list, meshes)),
                Err(error) => Err(error),
            }
            .map_err(|error| error.to_string());
            inbox.post(Event::Done(Box::new(move |core| core.models_listed(result)))).await;
        });
    }

    fn models_listed(&mut self, result: Result<(Vec<ModelInfo>, Vec<ModelAssetInfo>), String>) {
        self.end_work(&Work::ListModels);
        match result {
            Ok((list, meshes)) => {
                // The documents of models the library no longer has close.
                let gone: Vec<DocumentSubject> = self
                    .state
                    .shell
                    .documents
                    .iter()
                    .filter(|document| match &document.subject {
                        DocumentSubject::Model(id) => !list.iter().any(|model| model.id == *id),
                        DocumentSubject::Project => false,
                    })
                    .map(|document| document.subject.clone())
                    .collect();
                let view = &mut self.state.model_library;
                view.list = Some(list);
                view.meshes = Some(meshes);
                view.error = None;
                for subject in gone {
                    self.close_document(subject);
                }
                self.models_follow_library();
                self.profile_outline_follows_library();
            }
            Err(error) => self.state.model_library.error = Some(error),
        }
    }

    /// The Models library's models, which imports find fixtures among by name.
    pub(super) fn library_models(&self) -> Vec<Model> {
        self.state.model_library.list.iter().flatten().map(|listed| listed.model.clone()).collect()
    }

    /// The models the project keeps follow the library's of their ids (`models.put`): a model
    /// edited there reaches every setup that uses it.
    pub(super) fn models_follow_library(&mut self) {
        let models = self.library_models();
        if models.is_empty() || self.state.work.is(&Work::OpenProject) {
            return;
        }
        if let Err(reason) = self.try_edit(Edit::ModelsPut { models }) {
            log::info!("the project's models did not follow the Models library: {reason:?}");
        }
    }

    /// Tags a model with what it is for, or takes the tag off.
    pub(super) fn tag_model(&mut self, id: String, category: Category, on: bool) {
        let task = self.new_task("Tag model");
        let models = self.services.models.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = models.tag(id, category, on).await.map(|_| ()).map_err(|error| error.to_string());
            inbox.post(Event::Done(Box::new(move |core| core.model_changed(task, "tagged", result)))).await;
        });
    }

    /// Adds `path`, or the STEP files the user picks, one after another; a file that fails is
    /// reported and the rest go on.
    pub(super) fn add_model(&mut self, path: Option<PathBuf>) {
        let task = self.new_task("Add models");
        self.state.model_library.failures.clear();
        // Taken from now on, while the user picks the files too.
        self.state.model_library.busy = Some(String::new());
        let (dialogs, files, models) =
            (self.services.dialogs.clone(), self.services.files.clone(), self.services.models.clone());
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let paths = match path {
                Some(path) => vec![path],
                None => {
                    dialogs
                        .open_files("Add models".to_owned(), FileFilter::new("STEP", &STEP_EXTENSIONS))
                        .await
                }
            };
            if paths.is_empty() {
                inbox.post(Event::Done(Box::new(move |core| core.models_added(task, None)))).await;
                return;
            }
            let mut failures = Added::new();
            for path in paths {
                let file_name =
                    path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                let busy = file_name.clone();
                inbox
                    .post(Event::Done(Box::new(move |core| core.state.model_library.busy = Some(busy))))
                    .await;
                if let Err(error) = add_file(&*files, &*models, path, &file_name).await {
                    failures.push(Reason::About { name: file_name, reason: Box::new(error) });
                }
            }
            inbox.post(Event::Done(Box::new(move |core| core.models_added(task, Some(failures))))).await;
        });
    }

    /// Adding ended: `None` when the user picked no file.
    fn models_added(&mut self, task: TaskId, failures: Option<Added>) {
        let status = match &failures {
            None => TaskStatus::Cancelled,
            Some(failures) if failures.is_empty() => TaskStatus::Succeeded,
            Some(failures) => {
                TaskStatus::Failed(LibraryReason::NotAdded { failures: failures.clone() }.into())
            }
        };
        self.finish_task(task, status);
        let view = &mut self.state.model_library;
        view.busy = None;
        view.failures = failures.unwrap_or_default();
        self.list_models();
    }

    /// Removes the model; the Models dialog shows again, listed anew.
    pub(super) fn remove_model(&mut self, id: String) {
        let task = self.new_task("Remove model");
        let models = self.services.models.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = models.remove(id).await.map_err(|error| error.to_string());
            inbox.post(Event::Done(Box::new(move |core| core.model_changed(task, "removed", result)))).await;
        });
    }

    /// Keeps `model` as the user's own; `open` opens its document once it is kept.
    pub(super) fn put_model(&mut self, model: Model, open: bool) {
        let task = self.new_task("Change model");
        let models = self.services.models.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = models.put(model).await.map_err(|error| error.to_string());
            inbox.post(Event::Done(Box::new(move |core| core.model_kept(task, result, open)))).await;
        });
    }

    /// Makes the user's own copy of model `id`, one that comes with the app: the same model under
    /// its name and a new id, kept and opened. The project's setups on a machine copied are set up
    /// on the copy.
    pub(super) fn copy_model(&mut self, id: String) {
        let listed = self.state.model_library.list.as_deref().unwrap_or_default();
        let Some(kit) = listed.iter().find(|model| model.id == id) else {
            return self.refuse_with(ProjectReason::LibraryModelGone);
        };
        if !kit.bundled {
            return self.refuse_with(LibraryReason::OwnModelAlready);
        }
        let copy = (1..)
            .map(|n| match n {
                1 => format!("{id}-own"),
                n => format!("{id}-own-{n}"),
            })
            .find(|copy| listed.iter().all(|model| model.id != *copy))
            .unwrap_or_default();
        // Named as a copy, which the user renames to the name Autodesk Fusion gives its machine
        // when imports should find it; nothing is set up on it until the user chooses it.
        let name = (1..)
            .map(|n| match n {
                1 => format!("{} (copy)", kit.model.name),
                n => format!("{} (copy {n})", kit.model.name),
            })
            .find(|name| listed.iter().all(|model| model.model.name != *name))
            .unwrap_or_default();
        // A copy of a machine definition's machine is a machine of that machine definition.
        let machine = self.state.workspace.outline.definitions.iter().find(|held| held.machine_model == id);
        let of_kit = kit.model.definition.clone().or_else(|| machine.map(|held| held.id.clone()));
        let model = Model { id: copy, name, definition: of_kit, ..kit.model.clone() };
        self.put_model(model, true);
    }

    /// Sets what node `node` of `model` draws from `path`, or the STEP file a file dialog asks for:
    /// its mesh kept in the models store, then the model kept with it.
    pub(super) fn model_mesh(&mut self, id: String, node: NodePath, path: Option<PathBuf>) {
        let Some(model) = self.own_model(&id) else { return };
        if model.root.at(&node).is_none() {
            return self.refuse_with(LibraryReason::NotInModel);
        }
        if path.is_none() {
            let dialog = file_dialog(&self.state);
            if !dialog.allowed {
                return self.refuse(dialog);
            }
        }
        self.state.workspace.file_dialog |= path.is_none();
        let (dialogs, files, models) =
            (self.services.dialogs.clone(), self.services.files.clone(), self.services.models.clone());
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let asked = path.is_none();
            let path = match path {
                Some(path) => Some(path),
                None => dialogs
                    .open_files("Model Mesh".to_owned(), FileFilter::new("STEP", &STEP_EXTENSIONS))
                    .await
                    .into_iter()
                    .next(),
            };
            let kept = match path {
                Some(path) => Some(keep_mesh(&*files, &*models, path).await),
                None => None,
            };
            inbox
                .post(Event::Done(Box::new(move |core: &mut Core| {
                    if asked {
                        core.state.workspace.file_dialog = false;
                    }
                    match kept {
                        None => {}
                        Some(Ok(mesh)) => core.mesh_kept(&id, node, mesh),
                        Some(Err(error)) => core.notice(
                            NoticeLevel::Error,
                            LibraryReason::MeshNotSet { reason: Box::new(error) },
                        ),
                    }
                })))
                .await;
        });
    }

    /// A node's mesh kept in the store: the model `id` is kept drawing it there.
    fn mesh_kept(&mut self, id: &str, node: NodePath, mesh: MeshSource) {
        self.edit_model(id, &ModelEdit::Mesh { node, mesh });
    }

    /// A model kept: the library lists it as kept at once (its document shows it), then is listed
    /// anew, and the project's copy of it follows; `open` opens its document.
    fn model_kept(&mut self, task: TaskId, result: Result<ModelInfo, String>, open: bool) {
        match result {
            Ok(kept) => {
                self.finish_task(task, TaskStatus::Succeeded);
                let id = kept.id.clone();
                let list = self.state.model_library.list.get_or_insert_default();
                match list.iter_mut().find(|model| model.id == id) {
                    Some(held) => *held = kept,
                    None => list.insert(0, kept),
                }
                if open {
                    let document = self.open_document(DocumentSubject::Model(id));
                    self.show_page(Page::Document(document));
                }
            }
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.clone().into()));
                self.notice(NoticeLevel::Error, LibraryReason::ModelUnchanged { error: error.to_string() });
            }
        }
        self.list_models();
    }

    /// A model tagged or removed: the library is listed anew.
    fn model_changed(&mut self, task: TaskId, did: &str, result: Result<(), String>) {
        match result {
            Ok(()) => self.finish_task(task, TaskStatus::Succeeded),
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.clone().into()));
                self.notice(NoticeLevel::Error, format!("The model couldn't be {did}: {error}"));
            }
        }
        if matches!(self.state.shell.dialog, Some(Dialog::ConfirmRemoveModel { .. })) {
            self.state.shell.dialog = None;
        }
        self.list_models();
    }
}

impl Core {
    /// Sets the setup's part from `path`, or the STEP file a file dialog asks for: read, then
    /// `Edit::SetupPart`, one undo step, which checks it as the library checks a model.
    pub(super) fn part_model(&mut self, plate: SetupId, path: Option<PathBuf>) {
        if path.is_none() {
            let dialog = file_dialog(&self.state);
            if !dialog.allowed {
                return self.refuse(dialog);
            }
        }
        self.state.workspace.file_dialog |= path.is_none();
        let (dialogs, files) = (self.services.dialogs.clone(), self.services.files.clone());
        let post = self.project_post();
        self.spawn(async move {
            let asked = path.is_none();
            let path = match path {
                Some(path) => Some(path),
                None => dialogs
                    .open_files("Part Model".to_owned(), FileFilter::new("STEP", &STEP_EXTENSIONS))
                    .await
                    .into_iter()
                    .next(),
            };
            let read = match path {
                Some(path) => Some(read_part(&*files, path).await),
                None => None,
            };
            post.post(ProjectDone::PartModelRead { setup: plate, asked, read }).await;
        });
    }

    /// The part's model read: the setup takes it; None when the user picked no file. `asked`
    /// when a file dialog asked for it, which has closed.
    pub(super) fn part_model_read(
        &mut self,
        plate: SetupId,
        asked: bool,
        read: Option<Result<PartModel, Reason>>,
    ) {
        if asked {
            self.state.workspace.file_dialog = false;
        }
        match read {
            None => {}
            Some(Ok(model)) => self.edit(Edit::SetupPart { setup: plate, model: Some(model) }),
            Some(Err(error)) => {
                self.notice(NoticeLevel::Error, LibraryReason::PartNotSet { reason: Box::new(error) })
            }
        }
    }
}

/// Whether `path` names a STEP file, by its extension.
fn is_step(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|extension| STEP_EXTENSIONS.iter().any(|step| extension.eq_ignore_ascii_case(step)))
}

const NOT_STEP: LibraryReason = LibraryReason::ChooseStep;

/// Reads a part's model: a STEP file, named after it.
pub(super) async fn read_part(files: &dyn FilesPort, path: PathBuf) -> Result<PartModel, Reason> {
    if !is_step(&path) {
        return Err(NOT_STEP.into());
    }
    let bytes = files.read(path.clone()).await.map_err(|error| error.to_string())?;
    let name = path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().trim().to_owned());
    Ok(PartModel { name, step: bytes })
}

/// Reads a STEP file and keeps it as a mesh of the models store, named after it.
async fn keep_mesh(
    files: &dyn FilesPort,
    models: &dyn ModelsPort,
    path: PathBuf,
) -> Result<MeshSource, Reason> {
    let file_name =
        path.file_name().map_or_else(|| "model.step".to_owned(), |name| name.to_string_lossy().into_owned());
    let read = read_part(files, path).await?;
    let name = match read.name.is_empty() {
        true => "Model".to_owned(),
        false => read.name,
    };
    let upload = NewModel { name, file_name, format: ModelFormat::Step, bytes: read.step };
    models.add_mesh(upload).await.map_err(|error| error.to_string().into())
}

/// Reads one file and adds it to the library: a STEP file, named after it.
async fn add_file(
    files: &dyn FilesPort,
    models: &dyn ModelsPort,
    path: PathBuf,
    file_name: &str,
) -> Result<(), Reason> {
    if !is_step(&path) {
        return Err(NOT_STEP.into());
    }
    let bytes = files.read(path.clone()).await.map_err(|error| error.to_string())?;
    let stem = path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().trim().to_owned());
    let name = match stem.is_empty() {
        true => "Model".to_owned(),
        false => stem,
    };
    let model = NewModel { name, file_name: file_name.to_owned(), format: ModelFormat::Step, bytes };
    models.upload(model).await.map(|_| ()).map_err(|error| error.to_string().into())
}

/// What edits of model `id` typed one after another merge into one undo step by: a name.
fn merge_key(id: &str, edit: &ModelEdit) -> Option<String> {
    match edit {
        ModelEdit::Rename { .. } => Some(format!("model.rename:{id}")),
        ModelEdit::NodeName { node, .. } => Some(format!("model.nodeName:{id}:{node}")),
        ModelEdit::PointName { node, id: point, .. } => Some(format!("model.pointName:{id}:{node}:{point}")),
        _ => None,
    }
}
