//! Retrieving the machine's height map. The map itself is kept in the project
//! (`Outline::height_maps`, by device id), where Retrieve stores it.

use openspindle_ports::Millis;

use crate::policy::TaskId;

/// What the Measured heights dialog and the run's height-map review read besides the stored map:
/// a review takes the stored map of the connected device once its `received_at` is at or after
/// the pause's `JobWait::since`.
#[derive(Clone, Debug, Default)]
pub struct HeightMapView {
    /// The read under way, if any.
    pub reading: Option<TaskId>,
    /// Why the latest read failed; None after a successful one, and while one runs.
    pub error: Option<String>,
    /// When the latest successful read came back (app clock, ms since the Unix epoch).
    pub read_at: Option<Millis>,
}
