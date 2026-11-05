//! An operation run on its own, step by step (the domain's `interactive_plan` and
//! `compile_interactive`), as the ports' interactive flow: its spec and the program its draft
//! compiles to. A strategy run
//! from Probing is a new operation of it on a copy of its setup, made for the run alone.

use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::operations::operation::ProbingSource;
use openspindle_domain::operations::operation::{Operation, OperationSource};
use openspindle_domain::probing::interactive::{
    ChoiceTarget, InteractiveDraft, InteractiveMode, InteractiveParam, InteractivePlan, InteractiveResult,
    compile_interactive, interactive_inspection, interactive_plan, interactive_preview,
};
use openspindle_domain::probing::tasks::inspection::fit::{inspection_report, streamed_contacts};
use openspindle_domain::probing::tasks::inspection::plan::InspectionRun;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::workspace::workspace::{WorkspaceState, apply_command};
use openspindle_ports::{
    FlowChoice, FlowDraft, FlowResultKind, FlowRunMode, FlowSubject, FlowTool, InspectionReport,
    InteractiveProgram, InteractiveSpec, OperationId, ParamKey, ParamValue, PlanKey, Refusal, SetupId,
    StrategyPictureKey, ToolpathData,
};

use crate::edit::operation_params::{params, probing_run_add};
use openspindle_domain::probing::tasks::origin::result::probe_ball;

/// What the flow's bar calls a probing operation's run.
const TITLE: &str = "Interactive probing";
const NOT_INTERACTIVE: &str = "Not a probing operation that can run on its own.";
/// Why a run touch by touch has no touches.
const NOT_INSPECTION: &str = "Not an inspection that runs touch by touch.";
/// Every parameter a run may ask for, to find one by its key.
const PARAMS: [InteractiveParam; 15] = [
    InteractiveParam::DistanceX,
    InteractiveParam::DistanceY,
    InteractiveParam::Depth,
    InteractiveParam::ProbeTravel,
    InteractiveParam::Clearance,
    InteractiveParam::Points,
    InteractiveParam::Span,
    InteractiveParam::Approach,
    InteractiveParam::SizeX,
    InteractiveParam::SizeY,
    InteractiveParam::PointsPerSide,
    InteractiveParam::Overtravel,
    InteractiveParam::InspectionDepth,
    InteractiveParam::InspectionProbeTravel,
    InteractiveParam::Tolerance,
];
/// The id a strategy's run's operation starts from (`run_id`): it is only ever on a copy of its
/// setup.
const STRATEGY_RUN: &str = "interactive-run";

/// What a flow runs: the workspace its operation is in and the operation's id. For a strategy's
/// run, a copy of the workspace whose setup holds a new operation of the strategy at its
/// defaults, with the probe Probing picks bound as Add to setup binds it; the project keeps none.
struct Subject<'a> {
    state: Cow<'a, WorkspaceState>,
    plate: &'a SetupId,
    operation: String,
}

impl Subject<'_> {
    /// The subject's setup and operation in its workspace.
    fn found(&self) -> Option<(&Setup, &Operation)> {
        let plate = setup_of(&self.state, self.plate)?;
        let operation = plate.operations.iter().find(|item| item.id == self.operation)?;
        Some((plate, operation))
    }
}

/// The subject in the workspace; for a strategy, refused as Add to setup would be.
fn subject_of<'a>(state: &'a WorkspaceState, subject: &'a FlowSubject) -> Result<Subject<'a>, Refusal> {
    match subject {
        FlowSubject::Operation { setup: plate, operation } => {
            Ok(Subject { state: Cow::Borrowed(state), plate, operation: operation.0.clone() })
        }
        FlowSubject::Strategy { setup: plate, strategy, probe, .. } => {
            let held = setup_of(state, plate)
                .ok_or_else(|| Refusal::new("That setup is no longer in the project."))?;
            let id = run_id(held);
            let operation = OperationId::new(id.clone());
            let command = probing_run_add(state, plate, *strategy, probe.as_deref(), &operation)?;
            let run = apply_command(state, &command, 0.0).map_err(Refusal::new)?;
            Ok(Subject { state: Cow::Owned(run), plate, operation: id })
        }
    }
}

/// An id for a strategy's run no operation of the setup has.
fn run_id(plate: &Setup) -> String {
    let taken = |id: &str| plate.operations.iter().any(|operation| operation.id == id);
    (1..)
        .map(|n| format!("{STRATEGY_RUN}-{n}"))
        .find(|id| !taken(id))
        .unwrap_or_else(|| STRATEGY_RUN.to_owned())
}

/// A strategy's flow's title: its label in title case ("Straightness").
fn probing_title(label: &str) -> String {
    let words: Vec<String> = label
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
        })
        .collect();
    words.join(" ")
}

fn setup_of<'a>(state: &'a WorkspaceState, plate: &SetupId) -> Option<&'a Setup> {
    state.setups.iter().find(|item| item.id == plate.as_str()).map(|plate| plate.as_ref())
}

/// The flow for one of the workspace's operations, or a strategy's run on a setup; None for one
/// without an interactive run.
pub(crate) fn spec(state: &WorkspaceState, subject: &FlowSubject) -> Option<InteractiveSpec> {
    let resolved = subject_of(state, subject).ok()?;
    let (plate, operation) = resolved.found()?;
    let state = resolved.state.as_ref();
    let plan = interactive_plan(plate, operation, &state.tools)?;
    // A strategy's run starts on the choice it was started with, when it is one of the plan's.
    let variant = match subject {
        FlowSubject::Strategy { variant: Some(variant), .. } => {
            plan.choices.iter().copied().find(|choice| choice == variant)
        }
        _ => None,
    };
    let rows = params(plate, operation, state);
    let parameters = plan
        .parameters
        .iter()
        .filter_map(|param| rows.iter().find(|row| row.key == param_key(*param)).cloned())
        .collect();
    let picture = |variant: ChoiceTarget| picture(state, plate, operation, &plan, variant);
    // The operation's parameter the choices are values of.
    let choice_key = plan.choices.first().map(|choice| match choice {
        ChoiceTarget::Corner(_) => ParamKey::OriginCorner,
        ChoiceTarget::Axes(_) => ParamKey::OriginAxes,
        ChoiceTarget::Edge(_) => ParamKey::InspectionEdge,
        ChoiceTarget::Feature(_) => ParamKey::InspectionFeature,
    });
    let title = match &operation.source {
        OperationSource::Probing(source) => probing_title(source.strategy().label()),
        _ => TITLE.to_owned(),
    };
    Some(InteractiveSpec {
        title,
        tool: plan.tool.as_ref().map(|tool| FlowTool {
            number: tool.number,
            id: tool.id.clone(),
            label: tool.label.clone(),
        }),
        choices: plan
            .choices
            .iter()
            .map(|choice| FlowChoice { target: *choice, picture: picture(*choice) })
            .collect(),
        choice: variant.or(plan.choice),
        choice_key,
        parameters,
        result: match plan.result {
            InteractiveResult::WorkOffset => FlowResultKind::WorkOffset,
            InteractiveResult::Inspection => FlowResultKind::Inspection,
        },
        run: match plan.mode {
            InteractiveMode::Program => FlowRunMode::Program,
            InteractiveMode::Touches => FlowRunMode::Touches,
        },
        override_wcs: plan.override_wcs,
        override_forced: plan.forced.clone(),
    })
}

fn param_key(param: InteractiveParam) -> ParamKey {
    match param {
        InteractiveParam::DistanceX => ParamKey::OriginDistanceX,
        InteractiveParam::DistanceY => ParamKey::OriginDistanceY,
        InteractiveParam::Depth => ParamKey::OriginDepth,
        InteractiveParam::ProbeTravel => ParamKey::SingleSurfaceProbeTravel,
        InteractiveParam::Clearance => ParamKey::SingleSurfaceClearance,
        InteractiveParam::Tolerance => ParamKey::InspectionTolerance,
        InteractiveParam::Points => ParamKey::InspectionPoints,
        InteractiveParam::Span => ParamKey::InspectionSpan,
        InteractiveParam::Approach => ParamKey::InspectionApproach,
        InteractiveParam::SizeX => ParamKey::InspectionSizeX,
        InteractiveParam::SizeY => ParamKey::InspectionSizeY,
        InteractiveParam::PointsPerSide => ParamKey::InspectionPointsPerSide,
        InteractiveParam::Overtravel => ParamKey::InspectionOvertravel,
        InteractiveParam::InspectionDepth => ParamKey::InspectionDepth,
        InteractiveParam::InspectionProbeTravel => ParamKey::InspectionProbeTravel,
    }
}

/// A choice's tile: the operation's strategy picture on the setup's machine definition, with its probe, finding
/// the choice's corner (`variant`). None without the probe in the setup's table and library.
fn picture(
    state: &WorkspaceState,
    plate: &Setup,
    operation: &Operation,
    plan: &InteractivePlan,
    variant: ChoiceTarget,
) -> Option<StrategyPictureKey> {
    let OperationSource::Probing(source) = &operation.source else { return None };
    let number = plan.tool.as_ref()?.number;
    let entry = plate.tools.iter().find(|entry| entry.number == Some(number))?;
    let tool = state.tools.iter().find(|tool| Some(&tool.id) == entry.tool_id.as_ref())?;
    Some(StrategyPictureKey {
        definition: definition_for_setup(plate)?.id.to_owned(),
        strategy: source.strategy(),
        tool: tool.id.clone(),
        diameter_um: tool
            .diameter
            .filter(|value| value.is_finite())
            .map(|value| (value * 1000.0).round() as i64),
        variant: Some(variant),
    })
}

/// The domain's draft of the flow's: its choice, and the values it changed.
fn draft_of(draft: &FlowDraft) -> Result<InteractiveDraft, Refusal> {
    let mut domain = InteractiveDraft { choice: draft.choice, ..InteractiveDraft::default() };
    for (key, value) in &draft.values {
        let param = PARAMS
            .into_iter()
            .find(|param| param_key(*param) == *key)
            .ok_or_else(|| Refusal::new("The run has no such value."))?;
        match value {
            ParamValue::Number(number) => domain.values.push((param, *number)),
            ParamValue::Integer(number) => domain.values.push((param, *number as f64)),
            ParamValue::Unset => domain.unset.push(param),
            _ => return Err(Refusal::new("That is not a value for this run.")),
        }
    }
    Ok(domain)
}

/// The NC an interactive run of the subject sends: its operation alone with the draft, from where
/// the probe is, under its setup's assembly. The probe's tool change stays in it; the run keeps the
/// loaded probe.
pub(crate) fn program(
    state: &WorkspaceState,
    subject: &FlowSubject,
    draft: &FlowDraft,
) -> Result<InteractiveProgram, Refusal> {
    let resolved = subject_of(state, subject)?;
    let (plate, operation) = resolved.found().ok_or_else(|| Refusal::new(NOT_INTERACTIVE))?;
    let compiled = compile_interactive(plate, &operation.id, &draft_of(draft)?, &resolved.state.tools)
        .map_err(Refusal::new)?;
    let contacts = compiled
        .spans
        .iter()
        .filter(|span| crate::toolpaths::reports_contacts(plate, &span.operation_id))
        .map(|span| OperationId::new(span.operation_id.clone()))
        .collect();
    Ok(InteractiveProgram { source: compiled.program.lines.join("\n").into(), contacts })
}

/// The moves an interactive run of the subject makes, started where the probe is (`machine`,
/// machine coordinates), its firmware's routine included, as the 3D view draws a setup's
/// toolpath: in the setup's program coordinates. Only a picture; its key is of its moves.
pub(crate) fn preview(
    state: &WorkspaceState,
    subject: &FlowSubject,
    draft: &FlowDraft,
    bed: [f64; 3],
) -> Result<Arc<ToolpathData>, Refusal> {
    let resolved = subject_of(state, subject)?;
    let (plate, operation) = resolved.found().ok_or_else(|| Refusal::new(NOT_INTERACTIVE))?;
    let segments = interactive_preview(plate, &operation.id, &draft_of(draft)?, &resolved.state.tools, bed)
        .map_err(Refusal::new)?;
    let crate::toolpaths::Moves { from, to, kind, line } = crate::toolpaths::moves(&segments);
    let mut hasher = DefaultHasher::new();
    for (start, end) in from.iter().zip(to.iter()) {
        start.iter().chain(end).for_each(|value| value.to_bits().hash(&mut hasher));
    }
    kind.hash(&mut hasher);
    let data = ToolpathData::new(PlanKey(hasher.finish()), "".into(), from, to, kind, line, None, Vec::new())
        .map_err(|error| Refusal::new(error.to_string()))?;
    let runs = crate::toolpaths::drawn_runs(&data);
    let data = data.with_drawn(&runs).map_err(|error| Refusal::new(error.to_string()))?;
    Ok(Arc::new(data))
}

/// The touches an interactive inspection of the subject sends one by one: its operation with the
/// draft, from where the probe is, under its setup's assembly (`interactive_inspection`).
pub(crate) fn touches(
    state: &WorkspaceState,
    subject: &FlowSubject,
    draft: &FlowDraft,
) -> Result<Arc<InspectionRun>, Refusal> {
    let resolved = subject_of(state, subject)?;
    let (plate, operation) = resolved.found().ok_or_else(|| Refusal::new(NOT_INSPECTION))?;
    let (_, run) = interactive_inspection(plate, &operation.id, &draft_of(draft)?).map_err(Refusal::new)?;
    Ok(Arc::new(run))
}

/// What an interactive inspection of the subject measured from the slow contact of each of its
/// side touches (machine coordinates, in order), with its probe's ball: the domain's fit
/// (`inspection_report`). None where the contacts are not one per side touch, the probe has no
/// ball diameter, or they fit nothing.
pub(crate) fn report(
    state: &WorkspaceState,
    subject: &FlowSubject,
    draft: &FlowDraft,
    contacts: &[[f64; 3]],
) -> Option<InspectionReport> {
    let resolved = subject_of(state, subject).ok()?;
    let (plate, operation) = resolved.found()?;
    let (params, run) = interactive_inspection(plate, &operation.id, &draft_of(draft).ok()?).ok()?;
    let OperationSource::Probing(ProbingSource::Inspection(source)) = &operation.source else { return None };
    let ball = probe_ball(&resolved.state, plate, operation, source.probe)?;
    let sides = streamed_contacts(&run, contacts)?;
    let report = inspection_report(&params, &sides, ball)?;
    Some(crate::inspection::ports_report(&report, params.size))
}
