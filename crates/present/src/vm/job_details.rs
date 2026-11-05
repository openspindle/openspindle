//! The Job page's details column's view models (P03).

use std::sync::Arc;

use super::{
    DeviceCardVm, DiagnosisVm, FieldGroupVm, FieldVm, IssueVm, JobChecklistVm, JobStagesVm, JobToolbarVm,
    SaveAnchorVm, ToggleVm,
};

/// The Job panel: the device card and the job's toolbar on top, then
/// the setup, the checks before a job and the run's stages.
#[derive(Clone, Debug, PartialEq)]
pub struct JobDetailsVm {
    pub device: DeviceCardVm,
    /// What is wrong with the connected machine (P05), under the setup and its status.
    pub diagnosis: DiagnosisVm,
    pub toolbar: JobToolbarVm,
    pub summary: JobSummaryVm,
    /// The checks before Run, while the machine has no job; None once it has one (the stages
    /// show it, from compact Checks on).
    pub checklist: Option<JobChecklistVm>,
    /// The run's stages, with the job's progress, faults and messages.
    pub stages: JobStagesVm,
    /// Save as anchor, after probing an anchor.
    pub save_anchor: SaveAnchorVm,
    /// What the compiler found in the selected setup's program, errors first; the same `Arc`
    /// while the program is the same.
    pub diagnostics: Arc<Vec<IssueVm>>,
}

/// The setup the panel is about.
#[derive(Clone, Debug, PartialEq)]
pub struct JobSummaryVm {
    /// The selected setup's label ("Select Setup" without one); during a job, the setup it ran, or
    /// the job's name for a job this window did not start.
    pub title: String,
    /// "Started 18:08:43 UTC" for this window's job; None before a job and for another's.
    pub description: Option<String>,
    /// The line Run starts from, before a job, for a program that is ready.
    pub start_line: Option<FieldVm>,
    /// Skip First Tool Change, before a job, while the machine holds the program's first tool.
    pub keep_tool: Option<ToggleVm>,
    /// The setup's Accessories, as its panel in Prepare has them, before a job.
    pub accessories: Option<FieldGroupVm>,
}
