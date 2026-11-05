//! The camera stream: whether it plays, and the Device card's fullscreen.

use std::sync::Arc;

use openspindle_ports::CameraFrame;

#[derive(Clone, Debug, Default)]
pub struct CameraView {
    pub streaming: bool,
    pub starting: bool,
    pub fullscreen: bool,
    pub error: Option<String>,
    /// The stream's latest picture; None while it is closed.
    pub frame: Option<Arc<CameraFrame>>,
}
