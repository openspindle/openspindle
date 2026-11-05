//! The Job toolbar's view model (P03).

use super::ActionVm;

/// The top of the Job panel: the controls the job allows now. A machine action is pending, with
/// its pending label ("Sending…"), while its request is in flight.
#[derive(Clone, Debug, PartialEq)]
pub struct JobToolbarVm {
    /// What the job is waiting for you to do: Run before a job, Resume, or Tool Installed (a
    /// machine without a tool changer) while it waits.
    pub primary: Option<ActionVm>,
    /// What else the job allows: Pause while it runs, Clear Job once it ended.
    pub secondary: Vec<ActionVm>,
}
