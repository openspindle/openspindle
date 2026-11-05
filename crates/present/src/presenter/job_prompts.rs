//! The run's prompts (P04): the tool-change dialog and stage, the pause's, and the height map
//! review.

use openspindle_app::{AppState, Command, JobCmd, MachineCmd, Page};
use openspindle_ports::{
    FlatnessVerdict, HeightMap, HeightMapAnalysis, JobState, JobWait, MachineCommand, SetupToolOutline, Tool,
};

use super::height_grid::height_grid;
use openspindle_app::job::progress::{JobKind, Run};

use super::job_stages::{self, alert};
use super::{action, inspector_tools, machine};
use crate::format::time_of_day;
use crate::vm::{
    AlertVariantVm, AlertVm, HeightMapReviewVm, LoadingVm, ReadingVm, Severity, StageVm, ToolCardVm,
    ToolChangeDialogVm,
};

/// "Tool Change" while the machine waits for a manual tool change on the Job page and the user
/// has not dismissed it (the host shows it while no other dialog is open).
pub(super) fn dialog(state: &AppState) -> Option<ToolChangeDialogVm> {
    if state.shell.page != Page::Job {
        return None;
    }
    let run = Run::of(state);
    let (Some(job), JobKind::WaitingTool(wait)) = (run.job, run.kind) else {
        return None;
    };
    // On tool-changer machines, confirming would loosen the tool instead.
    if atc(state) || dismissed(state, job, wait) {
        return None;
    }
    let request = Request::of(&run, wait);
    Some(ToolChangeDialogVm {
        title: TOOL_CHANGE,
        tool: request.card(),
        note: request.note(),
        dismiss: action(state, "Dismiss", Command::Job(JobCmd::DismissPrompt)),
        confirm: action(state, TOOL_INSTALLED, machine(MachineCommand::ConfirmToolChange)),
    })
}

/// What the machine's wait for a tool is called: the card's status, the dialog's title and the
/// badge.
pub(super) const TOOL_CHANGE: &str = "Tool Change";

/// The button that answers a manual tool change, on the toolbar and in the dialog.
pub(super) const TOOL_INSTALLED: &str = "Tool Installed";

/// What a manual tool change adds to its operation's card: the tool to install, confirmed in the
/// dialog or with the toolbar's Tool Installed.
pub(super) fn tool_change(run: &Run<'_>, wait: &JobWait, card: &mut StageVm) {
    let request = Request::of(run, wait);
    card.tool = request.card();
    if let Some(tool) = request.tool {
        card.tool_details = tool_details(tool);
    }
    if let Some(note) = request.note() {
        card.description = Some(job_stages::text(&note));
    }
}

/// What the height map review adds to its operation's card: the map read during this pause, its
/// facts and heights, and Read Height Map.
pub(super) fn review_stage(state: &AppState, wait: &JobWait, card: &mut StageVm) {
    card.review = Some(review(state, wait));
}

fn review(state: &AppState, wait: &JobWait) -> HeightMapReviewVm {
    let view = &state.height_map;
    let reading = view.reading.is_some();
    let device = state.machine.snapshot.connection.device.as_ref().map(|device| device.machine_id());
    // Only a map read during this pause belongs to this review.
    let map = state
        .workspace
        .outline
        .height_maps
        .iter()
        .find(|stored| Some(&stored.device_id) == device.as_ref() && stored.map.received_at >= wait.since)
        .map(|stored| &stored.map);
    let retry = action(state, "Read Height Map", Command::Machine(MachineCmd::ReadHeightMap));
    let read_error = view.error.as_deref();
    let analysis = map.and_then(|map| {
        let (at, analysis) = state.job.session.as_ref()?.review.as_ref()?;
        (*at == map.received_at).then_some(analysis)
    });
    let (Some(map), Some(analysis)) = (map, analysis) else {
        let mut alerts = Vec::new();
        let loading = retry.pending().then(|| LoadingVm::new(retry.reason().unwrap_or_default()));
        let pending = None;
        if let (false, Some(error)) = (reading, read_error) {
            alerts.push(AlertVm::of(
                Severity::Error,
                Some("Height map not read".to_owned()),
                Some(error.to_owned()),
            ));
        }
        return HeightMapReviewVm { loading, pending, alerts, facts: Vec::new(), grid: None, retry };
    };
    let mut alerts = Vec::new();
    if let Some(error) = read_error {
        alerts.push(alert(AlertVariantVm::Destructive, None, None, error));
    }
    alerts.push(verdict(analysis));
    let outliers: Vec<(usize, usize)> =
        analysis.outliers.iter().map(|outlier| (outlier.row, outlier.column)).collect();
    HeightMapReviewVm {
        loading: None,
        pending: None,
        alerts,
        facts: review_facts(map, analysis),
        grid: Some(height_grid(
            &map.heights,
            map.x_coordinates.as_deref().zip(map.y_coordinates.as_deref()),
            map.columns,
            map.rows,
            false,
            &outliers,
        )),
        retry,
    }
}

/// The verdict on the surface.
fn verdict(analysis: &HeightMapAnalysis) -> AlertVm {
    let (title, variant, icon) = match analysis.verdict {
        FlatnessVerdict::Flat => ("Flat", AlertVariantVm::Default, Severity::Success.icon()),
        FlatnessVerdict::Uneven => ("Uneven", AlertVariantVm::Default, Severity::Warning.icon()),
        FlatnessVerdict::Unreliable => ("Unreliable", Severity::Error.alert(), Severity::Error.icon()),
    };
    AlertVm {
        variant,
        icon: Some(icon),
        title: Some(title.to_owned()),
        description: None,
        action: None,
        ..AlertVm::default()
    }
}

/// A relative height as the firmware reports it, signed, to three decimals.
fn height_text(value: f64) -> String {
    format!("{value:+.3}")
}

/// A height difference, unsigned, to three decimals.
fn span_text(value: f64) -> String {
    format!("{value:.3}")
}

/// The review's facts, then when the map was read. A fact the analysis lacks is left out.
fn review_facts(map: &HeightMap, analysis: &HeightMapAnalysis) -> Vec<ReadingVm> {
    let mut facts = Vec::new();
    let mismatch = match (analysis.size_matches, analysis.expected) {
        (Some(false), Some(expected)) => format!(" · probed {} × {}", expected.columns, expected.rows),
        _ => String::new(),
    };
    let statistics = analysis.statistics.as_ref();
    let surface = analysis.surface.as_ref();
    let grid = format!("{} × {}{mismatch}", analysis.size.columns, analysis.size.rows);
    facts.push(ReadingVm::new("Grid", grid, ""));
    if analysis.samples.valid != analysis.samples.total {
        let measured = format!("{} / {}", analysis.samples.valid, analysis.samples.total);
        facts.push(ReadingVm::new("Measured", measured, ""));
    }
    if !analysis.outliers.is_empty() {
        facts.push(ReadingVm::new("Outliers", analysis.outliers.len().to_string(), ""));
    }
    let mut mm = |label: &str, value: Option<f64>, format: fn(f64) -> String| {
        if let Some(value) = value {
            facts.push(ReadingVm::new(label, format(value), "mm"));
        }
    };
    mm("Minimum", statistics.map(|s| s.min), height_text);
    mm("Maximum", statistics.map(|s| s.max), height_text);
    mm("Mean", statistics.map(|s| s.mean), height_text);
    mm("Range", statistics.map(|s| s.range), span_text);
    mm("Tilt", surface.map(|s| s.tilt), span_text);
    mm("Flatness", surface.map(|s| s.flatness), span_text);
    facts.push(ReadingVm::new("Time", time_of_day(map.received_at), ""));
    facts
}

/// The tool a manual tool change waits for, as the setup was run.
struct Request<'a> {
    number: Option<i64>,
    /// That number's entry in the setup's tool table.
    entry: Option<&'a SetupToolOutline>,
    /// The library tool the entry held at Run, when the session has it.
    tool: Option<&'a Tool>,
}

impl<'a> Request<'a> {
    fn of(run: &Run<'a>, wait: &JobWait) -> Self {
        let number = wait.requested_tool;
        let (entry, tool) = match (number, run.subject.as_ref()) {
            (Some(number), Some(subject)) => subject.tool(number),
            _ => (None, None),
        };
        Self { number, entry, tool }
    }

    fn slot(&self) -> Option<String> {
        self.number.map(|number| format!("T{number}"))
    }

    /// The tool's card; by the entry's name alone while the library's tools are not at hand.
    fn card(&self) -> Option<ToolCardVm> {
        if let Some(tool) = self.tool {
            return Some(inspector_tools::shown(tool, self.slot()));
        }
        let name = self.entry.filter(|entry| entry.tool.is_some())?.name.clone()?;
        Some(inspector_tools::named(name, String::new(), self.slot(), None))
    }

    /// The slot alone, when the setup's tool cannot be shown.
    fn note(&self) -> Option<String> {
        match self.card() {
            Some(_) => None,
            None => self.slot(),
        }
    }
}

/// Product details worth checking against the tool in hand, those it has.
fn tool_details(tool: &Tool) -> Vec<ReadingVm> {
    let mut details = Vec::new();
    let mut add = |label: &'static str, value: Option<&str>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            details.push(ReadingVm::new(label, value, ""));
        }
    };
    add("Type", Some(&crate::vm::kind_label(tool.kind.name())));
    add("Vendor", tool.vendor.as_deref());
    add("Product", tool.product_id.as_deref());
    let material = tool.material.as_deref().map(crate::vm::kind_label);
    add("Material", material.as_deref());
    add("Coating", tool.coating.as_deref());
    details
}

fn atc(state: &AppState) -> bool {
    state.machine.snapshot.features.is_some_and(|features| features.atc)
}

/// The user dismissed this wait's dialog: it stays closed while the job waits there.
fn dismissed(state: &AppState, job: &JobState, wait: &JobWait) -> bool {
    state.job.prompt_dismissed.as_ref().is_some_and(|(id, line)| *id == job.id && *line == wait.line)
}
