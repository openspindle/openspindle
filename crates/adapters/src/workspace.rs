//! The workspace domain (`openspindle-domain`) and the project file (`openspindle-formats`) as
//! the app's `WorkspaceEngine` and `ProjectRepository`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use openspindle_domain::models::model::{ModelRef as DomainRef, ProjectModel};
use openspindle_domain::probing::tasks::grid::analysis::{HeightMapAnalysisOptions, analyze_height_map};
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::setup::work_origin::with_machine_work_offset;
use openspindle_domain::tools::tool::Tool;
use openspindle_domain::workspace::project_profile::ProjectProfile;
use openspindle_domain::workspace::workspace::{WorkspaceProject, WorkspaceState, apply_command};
use openspindle_formats::platform::files::FILE_KINDS;
use openspindle_formats::project::document::{models_in_use, project_document_with, project_workspace};
use openspindle_formats::project::project::{decode_project, encode_project};
use openspindle_formats::tool_library::catalog::load_starter_tools;
use openspindle_ports::{
    BoxFuture, Edit, FileKind, GridSize, HeightMap, HeightMapAnalysis, OpenedProject, Outline, PlanKey,
    ProjectError, ProjectRepository, ProjectView, Refusal, SetupId, WorkspaceDoc, WorkspaceEngine,
};
use openspindle_rules::RuleSettings;

use crate::host::HostModels;
use crate::outline;

/// The name and file a new project starts with.
const NEW_PROJECT_NAME: &str = "Untitled";
const NEW_PROJECT_FILE: &str = "Untitled.stpnc";

/// The setups' plan keys of one document, with the setups and tools they were worked out from,
/// so the next document reuses a key for every setup it shares unchanged.
pub(crate) struct PlanKeys {
    pub(crate) tools: Arc<Vec<Tool>>,
    pub(crate) rule_settings: RuleSettings,
    pub(crate) setups: HashMap<SetupId, (Arc<Setup>, PlanKey)>,
}

/// The domain's workspace as the app keeps it: an immutable state behind an `Arc` (its setups
/// shared with the documents before and after it; its models among them), and the setups' plan
/// keys, worked out once per document from those of the document it was edited from (`seed`).
pub struct DomainDoc {
    pub(crate) state: Arc<WorkspaceState>,
    pub(crate) keys: OnceLock<Arc<PlanKeys>>,
    pub(crate) seed: Option<Arc<PlanKeys>>,
}

impl DomainDoc {
    fn new(state: Arc<WorkspaceState>, seed: Option<Arc<PlanKeys>>) -> Self {
        Self { state, keys: OnceLock::new(), seed }
    }

    /// The workspace state.
    pub fn state(&self) -> &WorkspaceState {
        &self.state
    }

    /// The keys a document edited from this one starts from: this one's, else what this one
    /// would have started from. One generation of setups is kept for it at most.
    fn seed_for_next(&self) -> Option<Arc<PlanKeys>> {
        self.keys.get().cloned().or_else(|| self.seed.clone())
    }
}

pub(crate) fn domain_doc(doc: &WorkspaceDoc) -> Option<&DomainDoc> {
    doc.downcast::<DomainDoc>()
}

pub(crate) fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

/// The same setups: shared, else equal.
fn same_setups(a: &[Arc<Setup>], b: &[Arc<Setup>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

fn same_list<T: PartialEq>(a: &Arc<Vec<T>>, b: &Arc<Vec<T>>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// Everything an undo restores, which is everything but the selection.
fn same_but_selection(a: &WorkspaceState, b: &WorkspaceState) -> bool {
    same_setups(&a.setups, &b.setups)
        && same_list(&a.tools, &b.tools)
        && a.default_tool_id == b.default_tool_id
        && a.project == b.project
        && a.models == b.models
        && a.height_maps == b.height_maps
        && a.rule_settings == b.rule_settings
        && a.saved_positions == b.saved_positions
}

/// The workspace engine and project repository over the domain.
#[derive(Default)]
pub struct DomainWorkspace {
    /// What a new project's tool library starts with, read once.
    starter_tools: Arc<Vec<Tool>>,
    /// The Models library, whose models a project uses are saved with it; without it, a saved
    /// project holds only its own.
    library: Option<HostModels>,
}

impl std::fmt::Debug for DomainWorkspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomainWorkspace")
            .field("starter_tools", &self.starter_tools.len())
            .finish_non_exhaustive()
    }
}

impl DomainWorkspace {
    /// New projects start with the starter tools of the catalogs in
    /// `<assets_root>/tool-libraries`, read now. When they cannot be read, new projects start
    /// without tools, and the log says why.
    pub fn new(assets_root: &Path) -> Self {
        let libraries = assets_root.join("tool-libraries");
        let read = |file: &str| {
            let path = libraries.join(file);
            std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
        };
        let starter_tools = match load_starter_tools(&read) {
            Ok(tools) => {
                log::info!("new projects start with {} starter tools", tools.len());
                tools
            }
            Err(problem) => {
                log::warn!("new projects start without tools: the starter tools are unreadable ({problem})");
                vec![]
            }
        };
        Self { starter_tools: Arc::new(starter_tools), library: None }
    }

    /// Saved projects hold the models of `library` they use.
    pub fn with_models(self, library: HostModels) -> Self {
        Self { library: Some(library), ..self }
    }

    /// New projects start without tools.
    pub fn without_tools() -> Self {
        Self::default()
    }
}

impl WorkspaceEngine for DomainWorkspace {
    /// No setups, and the starter tools, the first the default.
    fn new_project(&self) -> WorkspaceDoc {
        let state = WorkspaceState {
            setups: vec![],
            selected_setup_id: None,
            tools: self.starter_tools.clone(),
            default_tool_id: self.starter_tools.first().map(|tool| tool.id.clone()),
            project: WorkspaceProject {
                name: NEW_PROJECT_NAME.to_owned(),
                file_name: NEW_PROJECT_FILE.to_owned(),
                profile: ProjectProfile::default(),
            },
            models: Default::default(),
            used_models: Default::default(),
            height_maps: Default::default(),
            rule_settings: Default::default(),
            saved_positions: vec![],
        };
        // One empty setup on the bare machine to start from, no stock: the first import takes its
        // place, keeping what was set up on it.
        let plate = crate::new_setup::starter_setup(&state);
        let state = WorkspaceState {
            selected_setup_id: Some(plate.id.clone()),
            setups: vec![Arc::new(openspindle_domain::setup::setup::Setup { example: true, ..plate })],
            ..state
        };
        WorkspaceDoc::new(DomainDoc::new(Arc::new(state), None))
    }

    fn apply(&self, doc: &WorkspaceDoc, edit: &Edit) -> Result<WorkspaceDoc, Refusal> {
        let current =
            domain_doc(doc).ok_or_else(|| Refusal::new("The project is not one this workspace made."))?;
        let command = crate::edit::command(edit, &current.state)?;
        let next = apply_command(&current.state, &command, now_ms()).map_err(Refusal::new)?;
        if next.selected_setup_id == current.state.selected_setup_id
            && same_but_selection(&next, &current.state)
        {
            // Nothing changed: the same document, so history sees no step.
            return Ok(doc.clone());
        }
        Ok(WorkspaceDoc::new(DomainDoc::new(Arc::new(next), current.seed_for_next())))
    }

    fn outline(&self, doc: &WorkspaceDoc) -> Result<Arc<Outline>, ProjectError> {
        let doc = domain_doc(doc).ok_or(ProjectError::ForeignDoc)?;
        Ok(Arc::new(outline::outline(&doc.state)))
    }

    fn on_machine(&self, doc: &WorkspaceDoc, device: &str, work_offset: [f64; 2]) -> WorkspaceDoc {
        let Some(current) = domain_doc(doc) else { return doc.clone() };
        let state = with_machine_work_offset(&current.state, device, work_offset);
        WorkspaceDoc::new(DomainDoc::new(Arc::new(state), current.seed_for_next()))
    }

    fn same_for_undo(&self, a: &WorkspaceDoc, b: &WorkspaceDoc) -> bool {
        if a.same(b) {
            return true;
        }
        match (domain_doc(a), domain_doc(b)) {
            (Some(a), Some(b)) => Arc::ptr_eq(&a.state, &b.state) || same_but_selection(&a.state, &b.state),
            _ => false,
        }
    }

    fn probe_found(
        &self,
        doc: &WorkspaceDoc,
        plate: &openspindle_ports::SetupId,
        measurement: &openspindle_ports::JobMeasurement,
    ) -> Option<[f64; 2]> {
        crate::probe_anchor::found(&domain_doc(doc)?.state, plate, measurement)
    }

    fn inspection(
        &self,
        doc: &WorkspaceDoc,
        plate: &openspindle_ports::SetupId,
        measurement: &openspindle_ports::JobMeasurement,
    ) -> Option<openspindle_ports::InspectionReport> {
        crate::inspection::report(&domain_doc(doc)?.state, plate, measurement)
    }

    fn moved_anchors(
        &self,
        anchors: &[openspindle_ports::AnchorPosition],
        anchor: &str,
        position: [f64; 2],
        follow: bool,
    ) -> Option<Vec<openspindle_ports::AnchorPosition>> {
        Some(crate::probe_anchor::moved(anchors, anchor, position, follow))
    }

    fn analyze_height_map(&self, map: &HeightMap, expected: Option<GridSize>) -> Option<HeightMapAnalysis> {
        let options = HeightMapAnalysisOptions { expected, ..Default::default() };
        Some(analyze_height_map(map, &options))
    }

    fn strategy_scene(
        &self,
        doc: &WorkspaceDoc,
        key: &openspindle_ports::StrategyPictureKey,
    ) -> Option<openspindle_ports::StrategyScene> {
        crate::strategy_scene::strategy_scene(&domain_doc(doc)?.state, key)
    }

    fn interactive(
        &self,
        doc: &WorkspaceDoc,
        subject: &openspindle_ports::FlowSubject,
    ) -> Option<openspindle_ports::InteractiveSpec> {
        crate::interactive::spec(&domain_doc(doc)?.state, subject)
    }

    fn interactive_program(
        &self,
        doc: &WorkspaceDoc,
        subject: &openspindle_ports::FlowSubject,
        draft: &openspindle_ports::FlowDraft,
    ) -> Result<openspindle_ports::InteractiveProgram, Refusal> {
        let current =
            domain_doc(doc).ok_or_else(|| Refusal::new("The project is not one this workspace made."))?;
        crate::interactive::program(&current.state, subject, draft)
    }

    fn interactive_preview(
        &self,
        doc: &WorkspaceDoc,
        subject: &openspindle_ports::FlowSubject,
        draft: &openspindle_ports::FlowDraft,
        bed: [f64; 3],
    ) -> Result<Arc<openspindle_ports::ToolpathData>, Refusal> {
        let current =
            domain_doc(doc).ok_or_else(|| Refusal::new("The project is not one this workspace made."))?;
        crate::interactive::preview(&current.state, subject, draft, bed)
    }

    fn interactive_touches(
        &self,
        doc: &WorkspaceDoc,
        subject: &openspindle_ports::FlowSubject,
        draft: &openspindle_ports::FlowDraft,
    ) -> Result<Arc<openspindle_ports::InspectionRun>, Refusal> {
        let current =
            domain_doc(doc).ok_or_else(|| Refusal::new("The project is not one this workspace made."))?;
        crate::interactive::touches(&current.state, subject, draft)
    }

    fn interactive_report(
        &self,
        doc: &WorkspaceDoc,
        subject: &openspindle_ports::FlowSubject,
        draft: &openspindle_ports::FlowDraft,
        contacts: &[[f64; 3]],
    ) -> Option<openspindle_ports::InspectionReport> {
        crate::interactive::report(&domain_doc(doc)?.state, subject, draft, contacts)
    }
}

fn io_error(path: &Path, error: &std::io::Error) -> ProjectError {
    ProjectError::Io { path: path.to_path_buf(), message: error.to_string() }
}

/// The file beside `path` a save is written to before it replaces `path`.
fn temporary_beside(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    name.push(".saving");
    path.with_file_name(name)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| NEW_PROJECT_FILE.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The models of the Models library the project uses that it does not have itself, read from
/// `library`; those it cannot read are left out (the save says so).
async fn library_models(state: &WorkspaceState, library: Option<&HostModels>) -> Vec<ProjectModel> {
    let Some(library) = library else { return Vec::new() };
    let mut models = Vec::new();
    for model in models_in_use(state) {
        let DomainRef::Library { id } = model else { continue };
        if state.models.contains_key(&id) || models.iter().any(|held: &ProjectModel| held.asset.id == id) {
            continue;
        }
        match library.project_model(&id).await {
            Ok(Some(model)) => models.push(model),
            Ok(None) => {}
            Err(error) => log::warn!("the Models library's model {id} was not read: {error}"),
        }
    }
    models
}

/// What a saved project lacks: each model it uses that neither it nor the Models library had.
fn missing_notices(state: &WorkspaceState, missing: &[String]) -> Vec<String> {
    let named = |id: &str| {
        state.used_models.iter().find_map(|model| {
            model
                .root
                .meshes()
                .into_iter()
                .any(|mesh| mesh.model_id() == Some(id))
                .then(|| model.name.clone())
        })
    };
    missing
        .iter()
        .map(|id| match named(id) {
            Some(name) => format!(
                "{name}'s model is no longer in the Models library, so the saved project draws it as a box."
            ),
            None => "A model the project uses is no longer in the Models library, so the saved project \
                     draws it as a box."
                .to_owned(),
        })
        .collect()
}

impl ProjectRepository for DomainWorkspace {
    fn file_kind(&self) -> FileKind {
        let project = &FILE_KINDS.project;
        FileKind { name: project.title, extensions: project.extensions }
    }

    fn open(&self, path: PathBuf) -> BoxFuture<'_, Result<OpenedProject, ProjectError>> {
        Box::pin(async move {
            let limit = FILE_KINDS.project.max_bytes;
            let size = tokio::fs::metadata(&path).await.map_err(|error| io_error(&path, &error))?.len();
            if size > limit as u64 {
                return Err(ProjectError::Format {
                    path,
                    message: format!("Projects are at most {} MiB.", limit / (1024 * 1024)),
                });
            }
            let text = tokio::fs::read_to_string(&path).await.map_err(|error| io_error(&path, &error))?;
            let name = file_name(&path);
            let decoded = tokio::task::spawn_blocking(move || {
                decode_project(&text).map(|document| {
                    let view =
                        ProjectView { visibility: document.visibility, hidden: document.hidden.clone() };
                    (project_workspace(document, &name), view)
                })
            })
            .await
            .map_err(|error| ProjectError::Format { path: path.clone(), message: error.to_string() })?;
            let (state, view) =
                decoded.map_err(|message| ProjectError::Format { path: path.clone(), message })?;
            log::info!("opened {} ({} setups)", path.display(), state.setups.len());
            Ok(OpenedProject { doc: WorkspaceDoc::new(DomainDoc::new(Arc::new(state), None)), view })
        })
    }

    fn save(
        &self,
        doc: WorkspaceDoc,
        view: ProjectView,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<String>, ProjectError>> {
        Box::pin(async move {
            let current = domain_doc(&doc).ok_or(ProjectError::ForeignDoc)?;
            let state = current.state.clone();
            let library = library_models(&state, self.library.as_ref()).await;
            let (document, missing) = project_document_with(&state, &library, view);
            let notices = missing_notices(&state, &missing);
            let encoded = tokio::task::spawn_blocking(move || encode_project(&document, now_ms()))
                .await
                .map_err(|error| ProjectError::Format { path: path.clone(), message: error.to_string() })?
                .map_err(|message| ProjectError::Format { path: path.clone(), message })?;
            // Written beside it first, so a failed save leaves the file as it was.
            let temporary = temporary_beside(&path);
            tokio::fs::write(&temporary, encoded.as_bytes())
                .await
                .map_err(|error| io_error(&temporary, &error))?;
            if let Err(error) = tokio::fs::rename(&temporary, &path).await {
                let _ = tokio::fs::remove_file(&temporary).await;
                return Err(io_error(&path, &error));
            }
            log::info!("saved {}", path.display());
            Ok(notices)
        })
    }
}
