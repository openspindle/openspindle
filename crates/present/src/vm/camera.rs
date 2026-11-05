//! The camera's view models (P15): the Device Camera card and the Job picture-in-picture.

use std::sync::Arc;

use openspindle_ports::CameraFrame;
use openspindle_scene::{LiveOverlay, Scene, VisualStyle};

use super::{ActionVm, BadgeVm, SelectFieldVm};

/// Where the camera's stream is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraPhase {
    #[default]
    Idle,
    Connecting,
    Live,
    Error,
}

/// What the camera's picture area shows.
#[derive(Clone, Debug, Default)]
pub enum CameraPictureVm {
    /// Nothing: the status shows instead.
    #[default]
    None,
    /// The stream's latest picture.
    Frame(Arc<CameraFrame>),
    /// What the simulator's camera would see, rendered from the scene.
    Simulated(SimulatedCameraVm),
}

impl PartialEq for CameraPictureVm {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Frame(a), Self::Frame(b)) => Arc::ptr_eq(a, b),
            (Self::Simulated(a), Self::Simulated(b)) => a == b,
            _ => false,
        }
    }
}

/// The machine's camera as the machine definition mounts it, over the shown setup's bed with the bed moved
/// under it as far as the spindle is, in the scene's coordinates.
#[derive(Clone, Debug)]
pub struct SimulatedCameraVm {
    pub scene: Arc<Scene>,
    pub live: LiveOverlay,
    pub style: VisualStyle,
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// The camera's whole picture: its vertical field of view in degrees, and its width over
    /// its height.
    pub fov: f32,
    pub camera_aspect: f32,
    /// The picture's width over its height, as the stream shows it.
    pub aspect: f32,
}

impl PartialEq for SimulatedCameraVm {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.scene, &other.scene)
            && self.live == other.live
            && self.style == other.style
            && self.eye == other.eye
            && self.target == other.target
            && self.fov == other.fov
            && self.camera_aspect == other.camera_aspect
            && self.aspect == other.aspect
    }
}

impl SimulatedCameraVm {
    /// The vertical field of view of a picture `aspect` wide, taken from the middle of the
    /// camera's whole picture: a wider one loses the top and bottom, a narrower one the sides
    pub fn fov_for(&self, aspect: f32) -> f32 {
        if aspect <= self.camera_aspect {
            return self.fov;
        }
        let tall = (self.fov.to_radians() / 2.0).tan() * (self.camera_aspect / aspect);
        tall.atan().to_degrees() * 2.0
    }
}

/// The camera's stream: its Start/Stop, status and picture, as the card and the
/// picture-in-picture both show it.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraFeedVm {
    pub phase: CameraPhase,
    /// "Start", "Stop" or "Retry".
    pub toggle: ActionVm,
    /// "Live" or "Connecting" while the stream is on.
    pub badge: Option<BadgeVm>,
    /// What shows while there is no picture: "Camera stopped", "Connecting to camera…",
    /// "Camera unavailable", "Camera offline".
    pub status: &'static str,
    pub picture: CameraPictureVm,
    /// "Fullscreen", with the icon that grows.
    pub fullscreen: ActionVm,
}

impl CameraFeedVm {
    /// Whether a picture shows (else the status does).
    pub fn showing(&self) -> bool {
        !matches!(self.picture, CameraPictureVm::None)
    }
}

/// The Device page's Camera card.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCameraVm {
    pub title: &'static str,
    pub feed: CameraFeedVm,
    /// "Video Size": the camera's stream size, saved as soon as one is chosen ("640 × 480", each
    /// saving its size, refused with why while one is saved; none selected while the size is
    /// unknown). Only for a machine whose configuration sets its camera.
    pub video_size: Option<SelectFieldVm>,
    /// The card fills the screen.
    pub fullscreen: bool,
    /// Leaves fullscreen, with the icon that shrinks.
    pub exit_fullscreen: ActionVm,
    /// The machine's Stop, shown in fullscreen, where it covers the shell header's.
    pub stop: ActionVm,
}

/// The camera's picture-in-picture over the Job page's 3D view, while a machine with a camera is
/// connected.
#[derive(Clone, Debug, PartialEq)]
pub struct JobCameraVm {
    pub shown: bool,
    /// "Camera", over the picture when it fills the screen.
    pub title: &'static str,
    pub feed: CameraFeedVm,
    /// The picture fills the screen.
    pub fullscreen: bool,
    /// Leaves fullscreen, with the icon that shrinks.
    pub exit_fullscreen: ActionVm,
    /// The machine's Stop, shown in fullscreen, where it covers the shell header's.
    pub stop: ActionVm,
    /// Twice the size.
    pub zoomed: bool,
    /// Minimized, only "Show Camera" shows.
    pub minimized: bool,
    /// "Zoom in" or "Zoom Out", with its icon.
    pub zoom: ActionVm,
    /// "Minimize" (Minus).
    pub minimize: ActionVm,
    /// "Show Camera" (Camera).
    pub restore: ActionVm,
}
