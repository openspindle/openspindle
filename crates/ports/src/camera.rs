//! The camera port: the machine's camera stream, decoded into pictures off the UI thread.

use std::sync::Arc;

use tokio::sync::watch;

use crate::BoxFuture;
use crate::machine::CameraFrame;

/// Why the camera does not stream.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CameraError {
    /// This build or this machine has no camera stream.
    #[error("{0}")]
    NotAvailable(String),
    /// The stream could not be opened or broke off.
    #[error("the camera stream failed: {0}")]
    Stream(String),
}

/// The camera stream. One stream at a time: starting another stops the first. Pictures are
/// latest-wins; a slow reader skips pictures and never holds up the stream.
pub trait CameraPort: Send + Sync {
    /// The latest picture; None while nothing streams.
    fn frames(&self) -> watch::Receiver<Option<Arc<CameraFrame>>>;
    /// Opens the stream at `url`, as the machine's firmware adapter names it. Ends once the
    /// stream is open or failed to open.
    fn start(&self, url: String) -> BoxFuture<'_, Result<(), CameraError>>;
    /// Closes the stream, at once; `frames` turns None.
    fn stop(&self);
}
