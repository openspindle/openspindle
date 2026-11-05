//! A picture from the machine's camera, decoded, as the camera port hands it out.

use std::fmt;
use std::sync::Arc;

/// One decoded camera picture: `width × height` pixels, RGBA8, rows top to bottom.
#[derive(Clone, PartialEq, Eq)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    /// When it arrived.
    pub at: u64,
}

impl CameraFrame {
    /// Whether `rgba` holds four bytes for every pixel.
    pub fn is_consistent(&self) -> bool {
        u64::from(self.width) * u64::from(self.height) * 4 == self.rgba.len() as u64
    }
}

impl fmt::Debug for CameraFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CameraFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}
