//! The Job page's own state: the preview's playback, the program this session sent last, and the
//! run's options, prompts and listing.

use std::sync::Arc;

use openspindle_ports::{HeightMapAnalysis, InspectionReport, SetupId, SetupOutline, Tool, ToolpathData};

use crate::app_core::checklist::RunChecks;
use crate::playback::JobPlayback;

/// The job page's own state.
#[derive(Debug)]
pub struct JobView {
    pub playback: JobPlayback,
    /// The program this session sent last, for telling its live progress from another's.
    pub last_run: Option<RunRecord>,
    /// Run keeps the tool the machine holds (Keep T).
    pub keep_tool: bool,
    /// The line the next Run starts from, for the program it was chosen in. Run uses it once.
    pub start: Option<StartLine>,
    /// The prompt the user dismissed: the job and the line it waited at.
    pub prompt_dismissed: Option<(String, Option<u64>)>,
    /// The listing keeps the line on show in view (on by default).
    pub follow: bool,
    /// The job the user scrubbed the timeline away from: the view shows the preview, not where
    /// that job is, until Back to live. Another job is followed again.
    pub detached_from: Option<String>,
    /// The console shows only entries after this sequence (Clear).
    pub console_cleared: Option<u64>,
    /// What the run checklist keeps from the background.
    pub checks: RunChecks,
    /// The setup, its tools and its plan as this window's latest Run sent them, while its job
    /// is on the machine: edits and other projects leave what the run shows unchanged.
    pub session: Option<RunSession>,
    /// What the job of the setup this app ran measured in its inspection, from the latest
    /// contacts it reported, and the job, measurement count and contact count it was read at.
    pub inspection: Option<InspectionReport>,
    pub inspected_in: Option<(String, usize, usize)>,
}

impl Default for JobView {
    fn default() -> Self {
        Self {
            playback: JobPlayback::default(),
            last_run: None,
            keep_tool: false,
            start: None,
            prompt_dismissed: None,
            follow: true,
            detached_from: None,
            console_cleared: None,
            checks: RunChecks::default(),
            session: None,
            inspection: None,
            inspected_in: None,
        }
    }
}

/// A line chosen to start Run from, and the program it is a line of: another program has no such
/// line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartLine {
    pub setup: SetupId,
    pub line: u64,
    pub program: Arc<str>,
}

/// A program Run sent: its request id, and the setup it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    pub id: String,
    pub setup: SetupId,
}

/// A run as it was sent: its request id, the setup's outline, the library
/// tools its tool table names, and the plan.
#[derive(Clone, Debug)]
pub struct RunSession {
    pub id: String,
    pub setup: SetupOutline,
    pub tools: Vec<Tool>,
    pub data: Arc<ToolpathData>,
    /// The line it started from, when not the first.
    pub start_line: Option<u64>,
    /// The height map review pause (`{job id}:{line}:{since}`) this run has read the map for.
    pub review_claimed: Option<String>,
    /// The review of the height map read at that pause, by the map's `received_at`: worked out
    /// once per map read.
    pub review: Option<(f64, HeightMapAnalysis)>,
}
