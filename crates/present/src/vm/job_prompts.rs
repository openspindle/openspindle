//! The run's prompts' view models (P04): the tool-change dialog and the height map review.

use super::{ActionVm, AlertVm, EmptyVm, HeightGridVm, LoadingVm, ReadingVm, ToolCardVm};

/// "Tool Change", the dialog on show while the machine waits for a manual tool change the user
/// has not dismissed: the tool to install, and its slot when the tool is unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolChangeDialogVm {
    /// "Tool Change".
    pub title: &'static str,
    pub tool: Option<ToolCardVm>,
    pub note: Option<String>,
    /// Closes the dialog; the job keeps waiting for Tool Installed.
    pub dismiss: ActionVm,
    /// "Tool Installed"; disabled while it is sent.
    pub confirm: ActionVm,
}

/// The height map review at its pause (`HeightMapReview`).
#[derive(Clone, Debug, PartialEq)]
pub struct HeightMapReviewVm {
    /// The read under way, until a map is read.
    pub loading: Option<LoadingVm>,
    /// None once a map is read.
    pub pending: Option<EmptyVm>,
    /// The verdict, or why the read failed.
    pub alerts: Vec<AlertVm>,
    pub facts: Vec<ReadingVm>,
    pub grid: Option<HeightGridVm>,
    /// "Retry Read" ("Reading…" while it reads).
    pub retry: ActionVm,
}
