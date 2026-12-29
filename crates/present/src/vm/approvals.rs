//! The approvals' view models: requests from other clients waiting for the user's approval.

use super::{ActionVm, BadgeVm, ReadingVm};

/// Requests from other clients waiting for the user's approval.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalsVm {
    /// How many wait.
    pub count: usize,
    /// The header badge: "1 request", "3 requests".
    pub badge: BadgeVm,
    /// The oldest, shown in full.
    pub current: Option<ApprovalVm>,
}

impl ApprovalsVm {
    /// How long a request shows before Approve takes a click, seconds: a click meant for the
    /// request before it (answered or expired, so this one took its place) cannot approve this
    /// one.
    pub const READ_TIME: f64 = 0.75;
    /// Approve's reason until then.
    pub const READ_FIRST: &'static str = "Read the request first.";
}

/// A request for approval: who asks, exactly what for, and the answers.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalVm {
    pub id: openspindle_app::ApprovalId,
    /// "Agent “claude”", "Script".
    pub client: String,
    /// The command with its values: "Jog X +10.000 mm at 25 %", "Run “Setup 1”".
    pub title: String,
    /// What it acts on, exactly: for Run the setup, program lines, moves, estimated time and the
    /// toolpath's bounds.
    pub details: Vec<ReadingVm>,
    /// What the machine's snapshot says to weigh first ("A job is running.").
    pub warning: Option<String>,
    /// Runs the requested command once; as available as that command is now.
    pub approve: ActionVm,
    pub deny: ActionVm,
    /// "asked 12 s ago · expires in 1:48".
    pub age: String,
}

impl ApprovalVm {
    /// Approve as it stands once the request has shown for [`ApprovalsVm::READ_TIME`] (`armed`);
    /// refused until then for [`ApprovalsVm::READ_FIRST`].
    pub fn approve_when(&self, armed: bool) -> ActionVm {
        match armed {
            true => self.approve.clone(),
            false => self.approve.clone().refused_for(Some(ApprovalsVm::READ_FIRST)),
        }
    }
}
