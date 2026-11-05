//! The setup's own state: a Read anchors fix under way, and the stored stock library's
//! loading.

use openspindle_ports::SetupId;

use crate::app_core::ProjectSession;
use crate::policy::TaskId;

#[derive(Clone, Debug, Default)]
pub struct SetupView {
    /// A setup's Read anchors fix: its anchors read.
    pub anchors_read: Option<AnchorsRead>,
}

/// A setup's Read anchors fix under way: once its anchors read lands, the device's profile keeps
/// them and the project takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorsRead {
    pub setup: SetupId,
    /// The anchors read it started.
    pub task: TaskId,
    /// When the anchors the snapshot held then were read: the read's own shows a newer time.
    pub anchors_before: Option<f64>,
    /// The project's device then: a project changed since takes no profile from the read.
    pub project_device: Option<String>,
    /// The project session it started in: a project opened or created since takes no profile
    /// from the read.
    pub(crate) session: ProjectSession,
}
