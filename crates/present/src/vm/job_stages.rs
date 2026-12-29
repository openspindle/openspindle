//! The run stages' view model (P04): the checks, the upload, every operation of the setup with
//! what the machine measured in it, and the end, one card each.

use super::{
    AlertVm, BadgeVm, HeaderVm, HeightGridVm, HeightMapReviewVm, LoadingVm, MediaVm, ProgressVm, ReadingVm,
    Severity, StatusLineVm, StatusVm, TextRun, ToolCardVm,
};
use crate::icon::IconId;

/// The run as stages. Empty without a setup and without a job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobStagesVm {
    /// A job is shown (any phase, until Dismiss): the stages carry its progress, faults and
    /// error, and the checklist is not drawn.
    pub job: bool,
    pub stages: Vec<StageVm>,
}

/// One stage's card: compact with its status, or, for the stage the job is in, with its prompt
/// or progress (`StageCard`).
#[derive(Clone, Debug, PartialEq)]
pub struct StageVm {
    /// Salts the card's id: "upload", an operation's id, "prompt", "finish".
    pub key: String,
    /// The stage's name, led by its status's icon and followed by its status ("Done"); a stage
    /// that works shows a spinner and what it does.
    pub header: HeaderVm,
    pub description: Option<Vec<TextRun>>,
    /// Upload or readback progress ("Transfer Progress").
    pub transfer: Option<ProgressVm>,
    pub progress: Option<StageProgressVm>,
    /// The tool to install, and its product details ("Kind", "probe").
    pub tool: Option<ToolCardVm>,
    pub tool_details: Vec<ReadingVm>,
    /// What the operation sets the machine to.
    pub settings: Option<OperationSettingsVm>,
    /// What the machine measured, as facts (`HeightMapFacts`): "Stock Top", "-76.170" led by Z.
    pub facts: Vec<ReadingVm>,
    /// An inspection's Pass or Fail within its tolerance ("Pass · ±0.05 mm").
    pub verdict: Option<BadgeVm>,
    /// A probed grid's heights.
    pub grid: Option<HeightGridVm>,
    /// Notes, the job's error, the overdue warning and the machine's errors, in order.
    pub alerts: Vec<AlertVm>,
    /// The height map review, at the review pause.
    pub review: Option<HeightMapReviewVm>,
}

impl StageVm {
    pub(crate) fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            header: HeaderVm::new(title),
            description: None,
            transfer: None,
            progress: None,
            tool: None,
            tool_details: Vec::new(),
            settings: None,
            facts: Vec::new(),
            verdict: None,
            grid: None,
            alerts: Vec::new(),
            review: None,
        }
    }
}

impl StageVm {
    /// The same card, its header showing `status`.
    pub(crate) fn set_status(&mut self, status: StageStatusVm) {
        let label = status.label;
        self.header.muted = status.idle;
        self.header.media = status.icon.map(MediaVm::Icon);
        self.header.status = match (status.icon, label.is_empty()) {
            (None, _) => Some(StatusVm::Loading(LoadingVm::new(label))),
            (Some(_), true) => None,
            (Some(_), false) => Some(StatusVm::Line(StatusLineVm::new(Severity::Info, label))),
        };
    }

    /// Whether its header shows a status: not the stage the job is in.
    pub(crate) fn has_status(&self) -> bool {
        self.header.media.is_some() || self.header.status.is_some()
    }
}

/// A stage's status ("Done") and its icon; a spinner without one. A stage that has not run shows
/// no label.
#[derive(Clone, Debug, PartialEq)]
pub struct StageStatusVm {
    pub label: &'static str,
    pub icon: Option<IconId>,
    /// It has not run: up next, or not run.
    pub idle: bool,
}

/// Where the job is (`JobProgressDetails`).
#[derive(Clone, Debug, PartialEq)]
pub struct StageProgressVm {
    /// "Current Program", "42%", with the line and the time it has played under it ("Line 101 of
    /// 136", "3:37"); those wait for the first line to play.
    pub bar: ProgressVm,
    /// The toolpath the line is in, when it is not the card's own.
    pub position: Option<String>,
}

/// What an operation sets the machine to, each by the icon the status card shows its reading
/// with, named by its hint (`OperationSettingsRow`).
#[derive(Clone, Debug, PartialEq)]
pub struct OperationSettingsVm {
    /// "12,000", "Off".
    pub spindle: Option<ReadingVm>,
    /// "On", "Off"; None where the setup leaves it to the machine.
    pub vacuum: Option<ReadingVm>,
    pub spindle_air: Option<ReadingVm>,
    /// "200–500".
    pub feed: Option<ReadingVm>,
}
