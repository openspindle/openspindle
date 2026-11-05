//! The ports the app consumes (project, toolpaths, machine, camera, diagnosis, assets,
//! preferences, dialogs and the host services) and their DTOs.
//!
//! Every other UI crate codes against these traits. Adapters implement them: `openspindle-adapters`,
//! over the domain, formats, machine controller and host services. Ports holds no runtime:
//! futures are boxed, and the machine port hands out `tokio::sync` receivers only.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub mod assets;
pub mod camera;
pub mod console_rules;
pub mod diagnosis;
pub mod dialogs;
pub mod host;
pub mod machine;
pub mod prefs;
pub mod project;
pub mod tool_numbers;
pub mod toolpath;

pub use assets::{AssetError, AssetSource, ModelKey, ModelRef, ModelStore};
pub use camera::{CameraError, CameraPort};
pub use console_rules::ConsoleRules;
pub use diagnosis::{Finding, FindingLevel, Inspection, MachineDiagnosis, Resolution};
pub use dialogs::FileDialogs;
pub use host::{
    AgentsPort, DiagnosticsSettings, FilesPort, FusionAddInPort, FusionPort, HostError, ImportPlanner,
    KicadPort, LastDevicePort, ModelsPort, PcbPort, PictureCache, PictureRenderer, ProfilesEngine,
    ReportsPort, SimulatorControl, StoragePort, ToolCatalogPort,
};
pub use machine::*;
pub use openspindle_domain::operations::operation::ProbingTask;
pub use openspindle_domain::probing::interactive::ChoiceTarget;
pub use openspindle_domain::probing::strategy::StrategyId;
pub use openspindle_domain::probing::tasks::inspection::params::{RectangularFeatureKind, StockSide};
pub use openspindle_domain::probing::tasks::inspection::plan::InspectionRun;
pub use openspindle_domain::probing::tasks::origin::params::{Probe3dAxes, Probe3dCorner};
pub use openspindle_domain::probing::touches::TouchRun;
pub use openspindle_domain::workspace::view_visibility::{
    HiddenItem, ProjectView, ViewVisibility, Visibility,
};
pub use prefs::{
    ImportedDocument, JobCameraPrefs, PanelWidths, PreferencesStore, PrefsError, ThemeMode, UiPrefs,
    ViewerProjection, ViewerStyle, WorkLightPrefs,
};
pub use project::*;
pub use tool_numbers::{KeptNumberOutline, ToolNumbersOutline};
pub use toolpath::{
    DiagnosticAction, DiagnosticLevel, DiagnosticPlace, DiagnosticSubject, DrawnMoves, GhostPath, MoveKind,
    MoveTiming, OperationParts, OperationSettings, OperationSpan, PausePoint, PauseReason, PlanKey,
    ProbePreview, ProbeTouch, ProgramEvent, ProgramEventKind, QuickFix, RunCheckGroup, SectionKind,
    SectionSpan, TimingBasis, TimingMachine, ToolpathData, ToolpathDiagnostic, ToolpathError,
    ToolpathProvider,
};

/// Milliseconds since the Unix epoch, for the timestamps the ports keep themselves (the machine's
/// own readings carry the contract's `f64` ones).
pub type Millis = u64;

/// A boxed future that can be sent to the runtime: what every async port method returns.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The ports an app runs on, as the composition root picks them.
#[derive(Clone)]
pub struct Services {
    pub workspace: Arc<dyn WorkspaceEngine>,
    pub projects: Arc<dyn ProjectRepository>,
    pub toolpaths: Arc<dyn ToolpathProvider>,
    pub machine: Arc<dyn MachinePort>,
    pub assets: Arc<dyn AssetSource>,
    /// Every model's bytes, whatever names it: the assets', the Models library's and the
    /// project's.
    pub model_store: Arc<dyn ModelStore>,
    pub prefs: Arc<dyn PreferencesStore>,
    /// The root's native dialogs.
    pub dialogs: Arc<dyn FileDialogs>,
    pub camera: Arc<dyn CameraPort>,
    pub diagnosis: Arc<dyn MachineDiagnosis>,
    /// The connected machine's program rules, held to a console line.
    pub console_rules: Arc<dyn ConsoleRules>,
    pub storage: Arc<dyn StoragePort>,
    /// The device profiles' rules; the profiles themselves are stored through `storage`.
    pub profiles: Arc<dyn ProfilesEngine>,
    pub models: Arc<dyn ModelsPort>,
    pub fusion: Arc<dyn FusionPort>,
    /// OpenSpindle's add-in in Autodesk Fusion's add-ins folder.
    pub fusion_add_in: Arc<dyn FusionAddInPort>,
    pub kicad: Arc<dyn KicadPort>,
    pub pcb: Arc<dyn PcbPort>,
    pub reports: Arc<dyn ReportsPort>,
    pub diagnostics: Arc<dyn DiagnosticsSettings>,
    pub last_device: Arc<dyn LastDevicePort>,
    pub simulator: Arc<dyn SimulatorControl>,
    pub import: Arc<dyn ImportPlanner>,
    pub files: Arc<dyn FilesPort>,
    pub tool_catalogs: Arc<dyn ToolCatalogPort>,
    /// The control channel's state and installing OpenSpindle in AI apps.
    pub agents: Arc<dyn AgentsPort>,
    /// Home's tiles' pictures, kept in the data folder.
    pub pictures: Arc<dyn PictureCache>,
    /// The root's, on the window's GPU.
    pub picture_renderer: Arc<dyn PictureRenderer>,
    /// The system's notifications (macOS, in an app bundle).
    pub notifications: Arc<dyn host::Notifications>,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services").finish_non_exhaustive()
    }
}
