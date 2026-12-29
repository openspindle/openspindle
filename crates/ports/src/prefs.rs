//! UI preferences: what the shell keeps between runs.

use serde::{Deserialize, Serialize};

use crate::BoxFuture;
use crate::machine::ConnectTarget;

/// Light, dark, or as the system is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Widths of the resizable panels, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelWidths {
    pub prepare_sidebar: f32,
    pub job_details: f32,
    pub job_program: f32,
}

impl Default for PanelWidths {
    fn default() -> Self {
        Self { prepare_sidebar: 420.0, job_details: 400.0, job_program: 360.0 }
    }
}

/// How the 3D views shade solids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewerStyle {
    Smooth,
    #[default]
    Edges,
}

/// How the 3D views project (Fusion's View › Camera).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewerProjection {
    Orthographic,
    Perspective,
    /// Perspective, but orthographic while a view looks along an axis.
    #[default]
    PerspectiveOrthoFaces,
}

/// When the app turns the work light off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkLightPrefs {
    /// Minutes the machine is idle before the app turns the light off; 0 never does.
    pub inactivity_minutes: u32,
    /// The light follows the spindle.
    pub follow_spindle: bool,
}

/// The Job page's camera picture-in-picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JobCameraPrefs {
    pub minimized: bool,
    pub zoomed: bool,
}

/// An Autodesk Fusion document imported from, kept for Home's Autodesk Fusion Documents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedDocument {
    /// Its data file's lineage id (`FusionProgram::document_id`).
    pub id: String,
    pub name: String,
    /// When it was last imported from or updated from, ms since the epoch.
    pub imported_at: crate::Millis,
}

/// The UI's preferences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPrefs {
    pub theme: ThemeMode,
    pub panel_widths: PanelWidths,
    /// Whether the viewers draw rapid moves.
    pub show_rapids: bool,
    pub visual_style: ViewerStyle,
    pub projection: ViewerProjection,
    pub work_light: WorkLightPrefs,
    pub job_camera: JobCameraPrefs,
    /// What the Connect dialog was last given by hand.
    pub last_connect: Option<ConnectTarget>,
    /// AI agents may reach the app on its control channel (off unless the user turns it on).
    pub allow_agents: bool,
    /// The projects opened or saved last, the latest first (Home's Recent projects).
    pub recent_projects: Vec<std::path::PathBuf>,
    /// The Autodesk Fusion documents imported from last, the latest first (Home's Autodesk Fusion
    /// Documents).
    pub imported_documents: Vec<ImportedDocument>,
    /// The library tools chosen last, by id, the latest first (the tool library's Recent).
    pub recent_tools: Vec<String>,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            theme: ThemeMode::default(),
            panel_widths: PanelWidths::default(),
            show_rapids: true,
            visual_style: ViewerStyle::default(),
            projection: ViewerProjection::default(),
            work_light: WorkLightPrefs::default(),
            job_camera: JobCameraPrefs::default(),
            last_connect: None,
            allow_agents: false,
            recent_projects: Vec::new(),
            imported_documents: Vec::new(),
            recent_tools: Vec::new(),
        }
    }
}

/// Why preferences could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PrefsError {
    #[error("could not read or write preferences: {0}")]
    Io(String),
    #[error("stored preferences are unreadable: {0}")]
    Format(String),
}

/// Where UI preferences are kept. Neither call blocks the caller.
pub trait PreferencesStore: Send + Sync {
    /// The stored preferences, or the defaults when none are stored.
    fn load(&self) -> BoxFuture<'_, Result<UiPrefs, PrefsError>>;
    fn save(&self, prefs: UiPrefs) -> BoxFuture<'_, Result<(), PrefsError>>;
}
