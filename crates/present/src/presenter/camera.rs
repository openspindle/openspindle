//! The camera (P15): the Device Camera card and the Job picture-in-picture, and on the simulator what its camera would see.

use std::sync::Arc;

use openspindle_app::{AppState, Command, DeviceCmd, Page};
use openspindle_ports::{JobCameraPrefs, SetupOutline};
use openspindle_scene::{LiveOverlay, Scene};

use super::{action, stop_action, viewport};
use crate::icon::IconId;
use crate::scene_build::SceneMemo;
use crate::vm::{
    ActionVm, BadgeVm, CameraFeedVm, CameraPhase, CameraPictureVm, DeviceCameraVm, JobCameraVm,
    SimulatedCameraVm, Tone,
};

pub(super) fn device(state: &AppState, scene: &Arc<Scene>, memo: &SceneMemo) -> DeviceCameraVm {
    DeviceCameraVm {
        title: "Camera",
        feed: feed(state, simulated(state, scene, memo, None)),
        video_size: super::device_accessories::video_size(state),
        fullscreen: state.camera.fullscreen,
        exit_fullscreen: exit_fullscreen(state),
        stop: stop_action(state),
    }
}

pub(super) fn job(state: &AppState, scene: &Arc<Scene>, memo: &SceneMemo) -> JobCameraVm {
    let snapshot = &state.machine.snapshot;
    let shown = snapshot.connection.device.is_some() && snapshot.features.as_ref().is_some_and(|f| f.camera);
    // While a job is followed, the picture shows the path cut so far, as the 3D view does.
    let playback = snapshot.job_active().then(|| viewport::job_playback(state, memo)).flatten();
    let prefs = state.prefs.prefs.job_camera;
    let set = |label: &str, prefs: JobCameraPrefs| device_action(state, label, DeviceCmd::JobCamera(prefs));
    let zoom = match prefs.zoomed {
        true => set("Zoom Out", JobCameraPrefs { zoomed: false, ..prefs }).with_icon(IconId::ZoomOut),
        false => set("Zoom in", JobCameraPrefs { zoomed: true, ..prefs }).with_icon(IconId::ZoomIn),
    };
    JobCameraVm {
        shown,
        title: "Camera",
        feed: feed(state, simulated(state, scene, memo, playback)),
        fullscreen: state.camera.fullscreen,
        exit_fullscreen: exit_fullscreen(state),
        stop: stop_action(state),
        zoomed: prefs.zoomed,
        minimized: prefs.minimized,
        zoom,
        minimize: set("Minimize", JobCameraPrefs { minimized: true, ..prefs }).with_icon(IconId::Minus),
        restore: set("Show Camera", JobCameraPrefs { minimized: false, ..prefs }).with_icon(IconId::Camera),
    }
}

/// Leaves fullscreen, its icon the one that shrinks.
fn exit_fullscreen(state: &AppState) -> ActionVm {
    device_action(state, "Exit Fullscreen", DeviceCmd::CameraFullscreen(false)).with_icon(IconId::Minimize2)
}

fn device_action(state: &AppState, label: &str, cmd: DeviceCmd) -> ActionVm {
    action(state, label, Command::Device(cmd))
}

/// The stream's buttons, status and picture; `simulated` is the picture on the simulator.
fn feed(state: &AppState, simulated: Option<SimulatedCameraVm>) -> CameraFeedVm {
    let snapshot = &state.machine.snapshot;
    let camera = &state.camera;
    let device = snapshot.connection.device.as_ref();
    let available = snapshot.features.as_ref().is_some_and(|f| f.camera);
    let simulator = device.is_some_and(|d| d.is_simulator());
    let hidden = state.shell.page == Page::Job && state.prefs.prefs.job_camera.minimized;
    let watching = camera.streaming && available && device.is_some() && !hidden;
    // The simulator has no stream to open: its picture is live at once. A stream without a
    // picture is connecting: opening, or opening again after it broke off.
    let phase = if watching && (camera.starting || camera.frame.is_none()) && !simulator {
        CameraPhase::Connecting
    } else if watching {
        CameraPhase::Live
    } else if camera.error.is_some() {
        CameraPhase::Error
    } else {
        CameraPhase::Idle
    };
    let toggle = match phase {
        CameraPhase::Connecting | CameraPhase::Live => {
            ActionVm { icon: Some(IconId::Square), ..device_action(state, "Stop", DeviceCmd::CameraStop) }
        }
        CameraPhase::Error => {
            ActionVm { icon: Some(IconId::Play), ..device_action(state, "Retry", DeviceCmd::CameraStart) }
        }
        CameraPhase::Idle => {
            ActionVm { icon: Some(IconId::Play), ..device_action(state, "Start", DeviceCmd::CameraStart) }
        }
    };
    let status = if device.is_none() {
        "Camera offline"
    } else if phase == CameraPhase::Error || !available {
        "Camera unavailable"
    } else if phase == CameraPhase::Connecting {
        "Connecting to camera…"
    } else {
        "Camera stopped"
    };
    let picture = match (phase, simulator) {
        (CameraPhase::Live, true) => simulated.map_or(CameraPictureVm::None, CameraPictureVm::Simulated),
        (CameraPhase::Live | CameraPhase::Connecting, false) => {
            camera.frame.clone().map_or(CameraPictureVm::None, CameraPictureVm::Frame)
        }
        _ => CameraPictureVm::None,
    };
    CameraFeedVm {
        phase,
        toggle,
        badge: match phase {
            CameraPhase::Live => Some(BadgeVm::new("Live", Tone::Secondary)),
            CameraPhase::Connecting => Some(BadgeVm::new("Connecting", Tone::Secondary)),
            CameraPhase::Idle | CameraPhase::Error => None,
        },
        status,
        picture,
        fullscreen: ActionVm {
            icon: Some(IconId::Maximize2),
            ..device_action(state, "Fullscreen", DeviceCmd::CameraFullscreen(true))
        },
    }
}

/// What the simulator's camera sees of the selected setup: the machine definition's camera over its bed, moved
/// along Y as far as the spindle is: where the machine reports it on
/// the setup's bed, else over the middle of the beds. None without a selected setup whose machine definition
/// has a camera.
fn simulated(
    state: &AppState,
    scene: &Arc<Scene>,
    memo: &SceneMemo,
    playback: Option<openspindle_scene::Playback>,
) -> Option<SimulatedCameraVm> {
    let outline = &state.workspace.outline;
    let id = outline.selected.as_ref()?;
    let index = outline.setups.iter().position(|plate| &plate.id == id)?;
    let plate = outline.setups.get(index)?;
    let camera = plate.camera.as_ref()?;
    let x = memo.layout().get(index).map_or(0.0, |layout| layout.offset_x());
    let middle = memo.bounds().map_or(0.0, |bounds| (bounds.min[1] + bounds.max[1]) / 2.0);
    let y = spindle_y(state, plate).unwrap_or(middle);
    let on_table = |[px, py, pz]: [f64; 3]| [(px + x) as f32, (py + y) as f32, pz as f32];
    let picture = state.configuration.configuration.as_ref().and_then(|c| c.camera_picture);
    let aspect = picture
        .filter(|p| p.width > 0 && p.height > 0)
        .map_or(camera.aspect, |p| f64::from(p.width) / f64::from(p.height));
    Some(SimulatedCameraVm {
        scene: Arc::clone(scene),
        live: LiveOverlay { playback, hover: None, highlight: None, ..LiveOverlay::default() },
        style: state.view.style,
        eye: on_table(camera.position),
        target: on_table(camera.target),
        fov: camera.fov as f32,
        camera_aspect: camera.aspect as f32,
        aspect: aspect as f32,
    })
}

/// Where the machine reports its spindle along the setup's bed's Y: its machine Y, moved by
/// where the setup's work origin is in machine coordinates and on the bed. None while either is
/// unknown.
fn spindle_y(state: &AppState, plate: &SetupOutline) -> Option<f64> {
    let telemetry = state.machine.snapshot.telemetry.as_ref()?;
    let machine = telemetry.machine?;
    let origin = plate.assembly.origin_machine?;
    Some(machine.y - (origin[1] - plate.wcs?.origin[1]))
}
