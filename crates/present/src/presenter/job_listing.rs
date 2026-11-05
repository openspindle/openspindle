//! The G-code listing (P26): the selected setup's program as the machine's firmware runs it once
//! the run checklist has checked it (P03's `checks.program`), else as compiled, with headers,
//! change marks and the line on show. The model is made once per program and check.

use std::collections::BTreeMap;
use std::sync::Arc;

use openspindle_app::{AppState, Command, JobCmd, PlaybackCmd, Slot, availability, start_line};
use openspindle_ports::{
    ChangeReason, OperationKind, PauseReason, PrepareResult, PreparedProgram, SectionKind, ToolpathData,
};

use super::action;
use super::diagnostics::DiagnosticLines;
use super::inspector_operation::task_icon;
use super::job_timeline::followed_line;
use crate::icon::IconId;
use crate::vm::{
    CodeListingVm, EmptyVm, HeaderVm, Listing, ListingHeaderVm, ListingModel, ListingVm, LoadingVm, ToggleVm,
};
use openspindle_app::job::progress::program_line;

/// What a listing model was made from: the program, its check, and the operations' icons.
struct Made {
    data: Arc<ToolpathData>,
    check: Option<Arc<PrepareResult>>,
    icons: Vec<(String, IconId)>,
    model: Arc<ListingModel>,
}

/// The listing of the program shown last.
#[derive(Default)]
pub(super) struct ListingMemo(Option<Made>);

impl ListingMemo {
    pub(super) fn vm(&mut self, state: &AppState, diagnostic_lines: Arc<DiagnosticLines>) -> ListingVm {
        let data = state.selected_toolpath().and_then(|slot| slot.ready());
        let check = data.and_then(|data| check(state, data));
        let rejected = match check.as_deref() {
            Some(PrepareResult::Refused { error, .. }) => Some(error.clone()),
            _ => None,
        };
        let model = data.map(|data| self.model(state, data, check));
        let follow = state.job.follow;
        let line = line_on_show(state);
        ListingVm {
            header: HeaderVm::new("G-code").with_toggle(ToggleVm {
                hint: None,
                label: "Follow".to_owned(),
                on: Some(follow),
                action: action(state, "Follow", Command::Job(JobCmd::Follow(!follow))),
            }),
            rejected,
            code: model.map(|model| CodeListingVm {
                model,
                line: (line > 0).then_some(line),
                marks: diagnostic_lines,
                seek: Some(availability(state, &Command::Playback(PlaybackCmd::SeekLine(1))).into()),
                follow,
                start: start_line(state).map(program_line),
                start_from: state
                    .machine
                    .snapshot
                    .job
                    .is_none()
                    .then(|| availability(state, &Command::Job(JobCmd::StartLine(None))).into()),
            }),
            loading: (state.selected_toolpath().is_some_and(|slot| slot.slot.is_pending()))
                .then(|| LoadingVm::new("Preparing the program…")),
            empty: EmptyVm::new("No program").with_icon(IconId::FileCode),
        }
    }

    fn model(
        &mut self,
        state: &AppState,
        data: &Arc<ToolpathData>,
        check: Option<Arc<PrepareResult>>,
    ) -> Arc<ListingModel> {
        let icons = operation_icons(state);
        if let Some(made) = &self.0
            && Arc::ptr_eq(&made.data, data)
            && same_check(&made.check, &check)
            && made.icons == icons
        {
            return Arc::clone(&made.model);
        }
        let model = Arc::new(model_of(data, check.as_deref(), &icons));
        self.0 = Some(Made { data: Arc::clone(data), check, icons, model: Arc::clone(&model) });
        model
    }
}

fn same_check(a: &Option<Arc<PrepareResult>>, b: &Option<Arc<PrepareResult>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The firmware's answer for `data`'s program on the connection the machine has now; None
/// while it is pending, failed, or for another program or connection.
fn check(state: &AppState, data: &ToolpathData) -> Option<Arc<PrepareResult>> {
    let check = state.job.checks.program.as_ref()?;
    let connection = &state.machine.snapshot.connection.id;
    if check.plan != data.key || check.connection != *connection {
        return None;
    }
    match &check.result {
        Slot::Ready(result) => Some(Arc::clone(result)),
        _ => None,
    }
}

/// The 1-based line the listing shows: where this window's job is while the views follow it,
/// else the preview's (0 while the whole program is on show).
fn line_on_show(state: &AppState) -> u32 {
    if let Some(line) = followed_line(state) {
        return line;
    }
    state.job.playback.frame.map_or(0, |frame| frame.line)
}

/// The selected setup's operations, by id, with their icons.
fn operation_icons(state: &AppState) -> Vec<(String, IconId)> {
    let Some(plate) = state.workspace.outline.selected_setup() else { return Vec::new() };
    plate
        .operations
        .iter()
        .map(|operation| {
            let icon = match operation.kind {
                OperationKind::File => IconId::FileCode2,
                OperationKind::Pcb => IconId::CircuitBoard,
                OperationKind::Probing => operation.task.map_or(IconId::ArrowDownToLine, task_icon),
            };
            (operation.id.as_str().to_owned(), icon)
        })
        .collect()
}

/// The header kinds in the order they stack above one line.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HeaderKind {
    Part,
    Operation,
    Pause,
    Section,
    Start,
}

/// The listing of `data`'s program, as `check` prepared it when it did.
fn model_of(data: &ToolpathData, check: Option<&PrepareResult>, icons: &[(String, IconId)]) -> ListingModel {
    let prepared: Option<&PreparedProgram> = match check {
        Some(PrepareResult::Prepared { program, .. }) => Some(program),
        _ => None,
    };
    let source = Listing::new(Arc::clone(&data.program));
    let (lines, source) = match prepared {
        Some(program) => (Listing::new(Arc::from(program.text.as_str())), Some(source)),
        None => (source, None),
    };
    let line_count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
    let mut headers: Vec<(HeaderKind, ListingHeaderVm)> = Vec::new();
    let mut header = |kind: HeaderKind, line: u32, label: String, icon: IconId| {
        headers.push((kind, ListingHeaderVm { line, label, icon, code: false }));
    };
    // A program sent as parts: where each part's file begins.
    let parts = prepared.map_or(&[][..], |program| &program.info.parts[..]);
    if parts.len() > 1 {
        for (index, part) in parts.iter().enumerate() {
            let label = format!("File {} of {}", index + 1, parts.len());
            header(HeaderKind::Part, program_line(part.start_line), label, IconId::Split);
        }
    }
    for span in data.operations.iter() {
        let icon =
            icons.iter().find(|(id, _)| id == span.id.as_str()).map_or(IconId::Layers3, |(_, icon)| *icon);
        header(HeaderKind::Operation, span.first_line, span.name.clone(), icon);
    }
    // Stops the dialect leaves out never pause the machine.
    let changes = prepared.map_or(&[][..], |program| &program.info.changes[..]);
    let left_out = |line: u32| {
        changes
            .iter()
            .any(|change| change.reason == ChangeReason::ToolChangeStop && program_line(change.line) == line)
    };
    for point in data.pause_points.iter().filter(|point| !left_out(point.line)) {
        header(HeaderKind::Pause, point.line, pause_label(point.reason).to_owned(), IconId::Pause);
    }
    // Pauses the NC writes as M600 itself have no compiled pause point.
    for &line in prepared.map_or(&[][..], |program| &program.info.pause_lines[..]) {
        let line = program_line(line);
        if !data.pause_points.iter().any(|point| point.line == line) {
            header(HeaderKind::Pause, line, pause_label(PauseReason::Program).to_owned(), IconId::Pause);
        }
    }
    for section in data.sections.iter() {
        if let Some(icon) = section_icon(section.kind) {
            header(HeaderKind::Section, section.first_line, section.name.clone(), icon);
        }
    }
    // What the machine plays before the line it starts from, right above that line.
    if let Some((start, part)) =
        prepared.and_then(|program| program.info.start.zip(program.info.parts.first()))
    {
        let line = program_line(start.line);
        headers.push((
            HeaderKind::Start,
            ListingHeaderVm {
                line,
                label: format!("Start from Line {line}"),
                icon: IconId::SkipForward,
                code: false,
            },
        ));
        for code in &part.before {
            let label = code.clone();
            headers.push((
                HeaderKind::Start,
                ListingHeaderVm { line, label, icon: IconId::ChevronRight, code: true },
            ));
        }
    }
    headers.retain(|(_, header)| header.line >= 1 && header.line <= line_count);
    headers.sort_by_key(|(kind, header)| (header.line, *kind));
    let changes = changes
        .iter()
        .map(|change| {
            let text = format!("{}: {} → {}", change_label(change.reason), change.before, change.after);
            (program_line(change.line), text)
        })
        .collect::<BTreeMap<_, _>>();
    ListingModel::new(lines, source, headers.into_iter().map(|(_, header)| header).collect(), changes)
}

/// A pause header's label.
fn pause_label(reason: PauseReason) -> &'static str {
    match reason {
        PauseReason::StopBefore => "Stop Before Operation",
        PauseReason::Review => "Height-map Review",
        PauseReason::Program => "Program Pause",
    }
}

/// What a dialect change did.
fn change_label(reason: ChangeReason) -> &'static str {
    match reason {
        ChangeReason::LineNumber => "Line number removed",
        ChangeReason::Case => "Uppercased",
        ChangeReason::Pause => "Program stop sent as M600",
        ChangeReason::ToolNumber => "Tool number added",
        ChangeReason::ToolChangeStop => "Stop left out after a tool change",
        ChangeReason::SpindleSpeed => "Spindle speed added",
    }
}

/// The icon of a section that begins a block; None for the sections that
/// get no header (notes, pauses, the end).
fn section_icon(kind: SectionKind) -> Option<IconId> {
    match kind {
        SectionKind::Setup => Some(IconId::Settings2),
        SectionKind::Toolpath => Some(IconId::Route),
        SectionKind::ToolChange => Some(IconId::Wrench),
        SectionKind::Probe => Some(IconId::LandPlot),
        SectionKind::SingleSurface => Some(IconId::ArrowDownToLine),
        SectionKind::Scan => Some(IconId::SquareDashed),
        SectionKind::Message => Some(IconId::MessageSquare),
        SectionKind::End | SectionKind::Metadata | SectionKind::Pause => None,
    }
}
