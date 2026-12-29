//! A probing operation run on its own, step by step: the steps it takes, the choices and values
//! it asks for, the program it runs with them (or, for an inspection, its touches one by one),
//! and where a point on the bed is on the machine for the user to bring the probe there.

use openspindle_reasons::{FlowReason, Reason};
use serde::{Deserialize, Serialize};

use crate::compile::compile::{CompiledSetup, compile_setup_where_the_tool_is};
use crate::diagnostics::Severity;
use crate::machines::catalog::{NO_DEFINITION, definition_for_setup};
use crate::models::composition::NodeId;
use crate::operations::operation::{Operation, OperationSource, ProbingSource, ProbingSourceOf, revise};
use crate::primitives::Point3;
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;
use crate::tools::tool_table::prune_tools;
use crate::workspace::firmware_setup::firmware_setup;
use openspindle_nc::gcode::{GCodeSegment, RAPID_FEED, parse_gcode};

use super::parameters::Ranged;
use super::placement::{ProbePlacement, ProbePositionPlacement, placement_height};
use super::strategies::{forced_work_offset, method_for, method_specs};
use super::strategy::{MachineProbing, StrategyId, TaskSpecs};
use super::tasks::inspection::params::{
    InspectionParams, InspectionStrategy, RectangularFeatureKind, StockSide, measured_edge, stock_edge,
};
use super::tasks::inspection::plan::{InspectionRun, edge_along, inspection_run};
use super::tasks::origin::params::{
    OriginParams, Probe3dAxes, Probe3dCorner, finds_corner, origin_params_issues, sets_work_z, with_corner,
};
use super::tasks::single_surface::params::SingleSurfaceParams;

/// The probe a run needs: its number in the setup's table, and the library tool's id and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveTool {
    pub number: i64,
    pub id: String,
    pub label: String,
}

/// One of a run's choices, by what it sets: a corner routine's corner, the axes a centre routine
/// centres, the side of the stock a straightness inspection measures, a rectangle's boss or pocket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceTarget {
    Corner(Probe3dCorner),
    Axes(Probe3dAxes),
    Edge(StockSide),
    Feature(RectangularFeatureKind),
}

impl ChoiceTarget {
    /// The value of the operation's parameter it sets.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Corner(Probe3dCorner::BackLeft) => "back-left",
            Self::Corner(Probe3dCorner::BackRight) => "back-right",
            Self::Corner(Probe3dCorner::FrontLeft) => "front-left",
            Self::Corner(Probe3dCorner::FrontRight) => "front-right",
            Self::Axes(Probe3dAxes::Xy) => "xy",
            Self::Axes(Probe3dAxes::X) => "x",
            Self::Axes(Probe3dAxes::Y) => "y",
            Self::Edge(StockSide::Front) => "stock/front",
            Self::Edge(StockSide::Back) => "stock/back",
            Self::Edge(StockSide::Left) => "stock/left",
            Self::Edge(StockSide::Right) => "stock/right",
            Self::Feature(feature) => feature.as_str(),
        }
    }
}

/// A parameter a run asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteractiveParam {
    /// A corner's or centre's travel out in X and in Y, and its depth below the top.
    DistanceX,
    DistanceY,
    Depth,
    /// A Z surface's search down, and its lift above the surface after.
    ProbeTravel,
    Clearance,
    /// A straightness inspection's points along its edge, their span, and how far outside it they
    /// start.
    Points,
    Span,
    Approach,
    /// A rectangle's nominal size, its points per side and how far past its sides it starts.
    SizeX,
    SizeY,
    PointsPerSide,
    Overtravel,
    /// How far below the top an inspection touches the sides, and how far down its touch on the
    /// top searches.
    InspectionDepth,
    InspectionProbeTravel,
    /// What an inspection's result passes within; it may stay empty (`InteractiveDraft::unset`).
    Tolerance,
}

/// What a run finishes with: the machine's work offset where it found it, or what an inspection
/// measured (it sets no work offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveResult {
    WorkOffset,
    Inspection,
}

/// How a run goes on the machine: its program played as a job, or its touches sent one by one,
/// each as its own command, so the machine reports each contact (`interactive_inspection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveMode {
    Program,
    Touches,
}

/// What running an operation on its own takes: the probe, the choices with the operation's own,
/// the parameters it asks for, what it finishes with and how it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractivePlan {
    pub tool: Option<InteractiveTool>,
    /// What it offers to choose; none for a run that only touches down where the probe is.
    pub choices: Vec<ChoiceTarget>,
    pub choice: Option<ChoiceTarget>,
    pub parameters: Vec<InteractiveParam>,
    pub result: InteractiveResult,
    pub mode: InteractiveMode,
    /// Override WCS as the operation keeps it: whether the run leaves the machine's work offset
    /// where it finds it. Off for an inspection, which sets none.
    pub override_wcs: bool,
    /// Why the run always writes the work offset: the method that runs it on the setup's machine
    /// cannot only measure (`ProbingMethod::forces_work_offset`). None where it can be turned off.
    pub forced: Option<String>,
}

/// The values gathered for a run; a parameter it does not hold keeps the operation's own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InteractiveDraft {
    /// One of the plan's choices.
    pub choice: Option<ChoiceTarget>,
    /// The parameters changed, mm or a count.
    pub values: Vec<(InteractiveParam, f64)>,
    /// The optional parameters emptied (an inspection's tolerance).
    pub unset: Vec<InteractiveParam>,
}

impl InteractiveDraft {
    /// The value changed for `param`, if it was.
    pub fn value(&self, param: InteractiveParam) -> Option<f64> {
        self.values.iter().find(|(changed, _)| *changed == param).map(|(_, value)| *value)
    }

    /// An optional parameter as the draft has it: Some(None) where it was emptied, Some(value)
    /// where it was changed, None where it keeps the operation's own.
    pub fn optional(&self, param: InteractiveParam) -> Option<Option<f64>> {
        match self.unset.contains(&param) {
            true => Some(None),
            false => self.value(param).map(Some),
        }
    }
}

/// The corners an outside or inside corner run finds, as the bed reads from above: the back two,
/// then the front two, left first.
pub const CORNER_CHOICES: [ChoiceTarget; 4] = [
    ChoiceTarget::Corner(Probe3dCorner::BackLeft),
    ChoiceTarget::Corner(Probe3dCorner::BackRight),
    ChoiceTarget::Corner(Probe3dCorner::FrontLeft),
    ChoiceTarget::Corner(Probe3dCorner::FrontRight),
];

/// The axes a pocket or boss centre run centres.
pub const AXES_CHOICES: [ChoiceTarget; 3] = [
    ChoiceTarget::Axes(Probe3dAxes::Xy),
    ChoiceTarget::Axes(Probe3dAxes::X),
    ChoiceTarget::Axes(Probe3dAxes::Y),
];

/// The sides of the stock a straightness inspection run measures: its top edges (`stock_edge`).
pub const EDGE_CHOICES: [ChoiceTarget; 4] = [
    ChoiceTarget::Edge(StockSide::Front),
    ChoiceTarget::Edge(StockSide::Back),
    ChoiceTarget::Edge(StockSide::Left),
    ChoiceTarget::Edge(StockSide::Right),
];

/// What a rectangle run measures.
pub const FEATURE_CHOICES: [ChoiceTarget; 2] = [
    ChoiceTarget::Feature(RectangularFeatureKind::Boss),
    ChoiceTarget::Feature(RectangularFeatureKind::Pocket),
];

/// Why an operation has no interactive run.
const NOT_INTERACTIVE: &str = "Not a probing operation that can run on its own.";

/// The probing strategies that run on their own, step by step (`interactive_plan`): an
/// operation of one from the setup tree, or the strategy itself from Probing: the origin
/// strategies and the Z surface play their program from where the probe is, and an
/// inspection's touches go one by one on every machine, so its contacts come back.
pub const INTERACTIVE_STRATEGIES: &[StrategyId] = &[
    StrategyId::OutsideCorner,
    StrategyId::InsideCorner,
    StrategyId::PocketCenter,
    StrategyId::BossCenter,
    StrategyId::SingleSurface,
    StrategyId::Straightness,
    StrategyId::RectangularFeature,
];

/// Whether a strategy runs on its own, step by step (`INTERACTIVE_STRATEGIES`).
pub fn interactive_strategy(id: StrategyId) -> bool {
    INTERACTIVE_STRATEGIES.contains(&id)
}

/// Whether a strategy's interactive run sends its touches one by one (`InteractiveMode::Touches`):
/// an inspection's. What blocks it in a job, a played file's contacts the machine does not
/// report, does not hold it back there.
pub fn runs_touch_by_touch(id: StrategyId) -> bool {
    interactive_strategy(id) && InspectionStrategy::of(id).is_some()
}

/// The probing source of an operation with an interactive run.
#[derive(Clone, Copy)]
enum InteractiveSource<'a> {
    /// An origin probing of an interactive strategy (its routine's).
    Origin(&'a ProbingSourceOf<OriginParams>),
    /// A Z surface.
    SingleSurface(&'a ProbingSourceOf<SingleSurfaceParams>),
    /// An inspection of an interactive strategy.
    Inspection(&'a ProbingSourceOf<InspectionParams>),
}

impl InteractiveSource<'_> {
    fn probe(self) -> i64 {
        match self {
            Self::Origin(source) => source.probe,
            Self::SingleSurface(source) => source.probe,
            Self::Inspection(source) => source.probe,
        }
    }
}

/// The operation's probing source, where it has an interactive run.
fn interactive_source(operation: &Operation) -> Option<InteractiveSource<'_>> {
    let OperationSource::Probing(source) = &operation.source else { return None };
    if !interactive_strategy(source.strategy()) {
        return None;
    }
    match source {
        ProbingSource::Origin(source) => Some(InteractiveSource::Origin(source)),
        ProbingSource::SingleSurface(source) => Some(InteractiveSource::SingleSurface(source)),
        ProbingSource::Inspection(source) => Some(InteractiveSource::Inspection(source)),
        ProbingSource::Grid(_) | ProbingSource::Outline(_) => None,
    }
}

/// The setup's table entry for the probe an operation selects: the entry its binding of the
/// probe's number maps it to, with the library tool it holds. None where the table has no
/// numbered entry for it, or the entry holds no tool of `library`.
fn probe_tool(plate: &Setup, operation: &Operation, probe: i64, library: &[Tool]) -> Option<InteractiveTool> {
    let binding = operation.tools.iter().find(|binding| binding.local == Some(probe))?;
    let entry = plate.tools.iter().find(|tool| tool.number == binding.setup)?;
    let number = entry.number?;
    let tool = library.iter().find(|tool| Some(&tool.id) == entry.tool_id.as_ref())?;
    Some(InteractiveTool { number, id: tool.id.clone(), label: tool.name.clone() })
}

/// The choice an inspection's parameters hold: the side of the stock a straightness inspection
/// measures (none for another edge), a rectangle's feature.
fn inspection_choice(params: &InspectionParams, stock: Option<&NodeId>) -> Option<ChoiceTarget> {
    match params.strategy {
        InspectionStrategy::Straightness => {
            let (stock, edge) = (stock?, measured_edge(params, Some(stock?))?);
            EDGE_CHOICES
                .into_iter()
                .find(|choice| matches!(choice, ChoiceTarget::Edge(side) if stock_edge(stock, *side) == edge))
        }
        InspectionStrategy::RectangularFeature => Some(ChoiceTarget::Feature(params.feature)),
    }
}

/// Why the run of an operation on the setup always writes the work offset: the method that runs
/// it from where the probe is (`drafted`) on the setup's machine cannot only measure. None where
/// it can, or the machine does not probe (or no machine definition has it).
fn run_forced(plate: &Setup, operation: &Operation) -> Option<String> {
    let machine = definition_for_setup(plate)?.probing.as_ref()?;
    let source = drafted(operation, plate, &InteractiveDraft::default()).ok()?;
    let method = method_for(&source, machine, Some(plate))?;
    forced_work_offset(method, &source)
}

/// What running an operation of the setup on its own takes; None for an operation without such a
/// run (`interactive_source`). `library` is the tool library the setup's table refers to.
pub fn interactive_plan(plate: &Setup, operation: &Operation, library: &[Tool]) -> Option<InteractivePlan> {
    let source = interactive_source(operation)?;
    let tool = probe_tool(plate, operation, source.probe(), library);
    let forced = run_forced(plate, operation);
    Some(match source {
        InteractiveSource::Origin(source) => {
            let params = &source.params;
            let (choices, choice) = match finds_corner(params.strategy) {
                true => (CORNER_CHOICES.to_vec(), ChoiceTarget::Corner(params.corner)),
                false => (AXES_CHOICES.to_vec(), ChoiceTarget::Axes(params.axes)),
            };
            let mut parameters = vec![InteractiveParam::DistanceX, InteractiveParam::DistanceY];
            if sets_work_z(params.strategy) {
                parameters.push(InteractiveParam::Depth);
            }
            InteractivePlan {
                tool,
                choice: Some(choice),
                choices,
                parameters,
                result: InteractiveResult::WorkOffset,
                mode: InteractiveMode::Program,
                override_wcs: params.override_wcs,
                forced,
            }
        }
        // Nothing to choose: it touches straight down from where the probe is.
        InteractiveSource::SingleSurface(source) => InteractivePlan {
            tool,
            choices: vec![],
            choice: None,
            parameters: vec![InteractiveParam::ProbeTravel, InteractiveParam::Clearance],
            result: InteractiveResult::WorkOffset,
            mode: InteractiveMode::Program,
            override_wcs: source.params.override_wcs,
            forced,
        },
        InteractiveSource::Inspection(source) => {
            let (choices, parameters) = match source.params.strategy {
                InspectionStrategy::Straightness => (
                    EDGE_CHOICES.to_vec(),
                    vec![
                        InteractiveParam::Points,
                        InteractiveParam::Span,
                        InteractiveParam::InspectionDepth,
                        InteractiveParam::InspectionProbeTravel,
                        InteractiveParam::Approach,
                        InteractiveParam::Tolerance,
                    ],
                ),
                InspectionStrategy::RectangularFeature => (
                    FEATURE_CHOICES.to_vec(),
                    vec![
                        InteractiveParam::SizeX,
                        InteractiveParam::SizeY,
                        InteractiveParam::PointsPerSide,
                        InteractiveParam::InspectionDepth,
                        InteractiveParam::InspectionProbeTravel,
                        InteractiveParam::Overtravel,
                        InteractiveParam::Tolerance,
                    ],
                ),
            };
            InteractivePlan {
                tool,
                choices,
                choice: inspection_choice(&source.params, plate.assembly.stock.as_ref()),
                parameters,
                result: InteractiveResult::Inspection,
                mode: InteractiveMode::Touches,
                override_wcs: false,
                forced: None,
            }
        }
    })
}

/// Where an interactive run starts: exactly where the machine holds the probe, the user having
/// brought it there (`ProbePositionPlacement::held`), keeping the height `held` had.
fn held_here(held: &ProbePlacement) -> ProbePlacement {
    ProbePlacement::ProbePosition(ProbePositionPlacement { height: placement_height(held), held: true })
}

/// The draft's choice, of `choices`; None without one, Err for one they do not offer.
fn chosen(draft: &InteractiveDraft, choices: &[ChoiceTarget]) -> Result<Option<ChoiceTarget>, String> {
    match draft.choice {
        Some(choice) if !choices.contains(&choice) => Err("Choose one of the choices.".to_owned()),
        choice => Ok(choice),
    }
}

/// An origin's parameters with a draft's corner or axes and values, started where the probe is.
/// Its program always writes the work offset it finds: a run that keeps the machine's puts it back
/// after (the flow's Override WCS).
fn origin_with_draft(
    held: &OriginParams,
    plate: &Setup,
    draft: &InteractiveDraft,
) -> Result<OriginParams, String> {
    let choices = match finds_corner(held.strategy) {
        true => CORNER_CHOICES.as_slice(),
        false => AXES_CHOICES.as_slice(),
    };
    let (corner, axes) = match chosen(draft, choices)? {
        Some(ChoiceTarget::Corner(corner)) => (corner, held.axes),
        Some(ChoiceTarget::Axes(axes)) => (held.corner, axes),
        _ => (held.corner, held.axes),
    };
    let [x, y] = held.distance;
    Ok(OriginParams {
        axes,
        distance: [
            draft.value(InteractiveParam::DistanceX).unwrap_or(x),
            draft.value(InteractiveParam::DistanceY).unwrap_or(y),
        ],
        depth: draft.value(InteractiveParam::Depth).unwrap_or(held.depth),
        placement: held_here(&held.placement),
        override_wcs: true,
        ..with_corner(held, plate, corner)
    })
}

/// A Z surface's parameters with a draft's values, touching straight down from where the probe
/// is. Its program always sets work Z, as an origin's sets its zero.
fn single_surface_with_draft(held: &SingleSurfaceParams, draft: &InteractiveDraft) -> SingleSurfaceParams {
    SingleSurfaceParams {
        probe_travel: draft.value(InteractiveParam::ProbeTravel).unwrap_or(held.probe_travel),
        clearance: draft.value(InteractiveParam::Clearance).unwrap_or(held.clearance),
        placement: held_here(&ProbePlacement::probe_position()),
        override_wcs: true,
    }
}

/// An inspection's parameters with a draft's edge or feature and values, started where the
/// probe is.
fn inspection_with_draft(
    held: &InspectionParams,
    plate: &Setup,
    draft: &InteractiveDraft,
) -> Result<InspectionParams, String> {
    let choices = match held.strategy {
        InspectionStrategy::Straightness => EDGE_CHOICES.as_slice(),
        InspectionStrategy::RectangularFeature => FEATURE_CHOICES.as_slice(),
    };
    let mut params = held.clone();
    match chosen(draft, choices)? {
        Some(ChoiceTarget::Edge(side)) => {
            let stock =
                plate.assembly.stock.as_ref().ok_or("The setup has no stock to measure an edge of.")?;
            params.edge = Some(stock_edge(stock, side));
        }
        Some(ChoiceTarget::Feature(feature)) => params.feature = feature,
        Some(ChoiceTarget::Corner(_) | ChoiceTarget::Axes(_)) | None => {}
    }
    let count =
        |param: InteractiveParam, held: i64| draft.value(param).map_or(held, |value| value.round() as i64);
    let length = |param: InteractiveParam, held: f64| draft.value(param).unwrap_or(held);
    params.points = count(InteractiveParam::Points, held.points);
    params.span = length(InteractiveParam::Span, held.span);
    params.approach = length(InteractiveParam::Approach, held.approach);
    params.size =
        [length(InteractiveParam::SizeX, held.size[0]), length(InteractiveParam::SizeY, held.size[1])];
    params.points_per_side = count(InteractiveParam::PointsPerSide, held.points_per_side);
    params.overtravel = length(InteractiveParam::Overtravel, held.overtravel);
    params.depth = length(InteractiveParam::InspectionDepth, held.depth);
    params.probe_travel = length(InteractiveParam::InspectionProbeTravel, held.probe_travel);
    if let Some(tolerance) = draft.optional(InteractiveParam::Tolerance) {
        params.tolerance = tolerance;
    }
    params.placement = held_here(&held.placement);
    Ok(params)
}

/// The operation's probing source with a draft's choice and values, started where the probe is
/// (keeping the height its placement had), whatever its ranges.
fn drafted(operation: &Operation, plate: &Setup, draft: &InteractiveDraft) -> Result<ProbingSource, String> {
    Ok(match interactive_source(operation) {
        None => return Err(NOT_INTERACTIVE.to_owned()),
        Some(InteractiveSource::Origin(source)) => ProbingSource::Origin(ProbingSourceOf {
            params: origin_with_draft(&source.params, plate, draft)?,
            ..source.clone()
        }),
        Some(InteractiveSource::SingleSurface(source)) => ProbingSource::SingleSurface(ProbingSourceOf {
            params: single_surface_with_draft(&source.params, draft),
            ..source.clone()
        }),
        Some(InteractiveSource::Inspection(source)) => ProbingSource::Inspection(ProbingSourceOf {
            params: inspection_with_draft(&source.params, plate, draft)?,
            ..source.clone()
        }),
    })
}

/// The operation with a draft's values (`drafted`), held to the ranges of the method that runs
/// it on `machine` (on `setup`, where given): the first reason they are not within them is the
/// refusal.
fn with_draft(
    operation: &Operation,
    draft: &InteractiveDraft,
    machine: Option<&MachineProbing>,
    plate: &Setup,
) -> Result<Operation, Reason> {
    let next = drafted(operation, plate, draft)?;
    let issues = match (&next, method_specs(&next, machine, Some(plate))) {
        (ProbingSource::Origin(source), Some(TaskSpecs::Origin(specs))) => {
            origin_params_issues(&source.params, &specs)
        }
        (ProbingSource::Origin(source), _) => source.params.issues().into_iter().map(Reason::from).collect(),
        (ProbingSource::SingleSurface(source), Some(TaskSpecs::SingleSurface(specs))) => {
            source.params.ranged_issues(&specs)
        }
        (ProbingSource::SingleSurface(source), _) => {
            source.params.issues().into_iter().map(Reason::from).collect()
        }
        (ProbingSource::Inspection(source), Some(TaskSpecs::Inspection(specs))) => {
            source.params.ranged_issues(&specs)
        }
        (ProbingSource::Inspection(source), _) => {
            source.params.issues().into_iter().map(Reason::from).collect()
        }
        _ => vec![],
    };
    if let Some(issue) = issues.into_iter().next() {
        return Err(issue);
    }
    Ok(revise(operation, |revised| revised.source = OperationSource::Probing(next)))
}

/// The direction a straightness inspection's measured edge runs in on the setup, which it needs; a
/// rectangle measures no edge and has none. Refused for a straightness inspection whose edge the
/// setup does not have.
fn run_direction(plate: &Setup, params: &InspectionParams) -> Result<Option<[f64; 2]>, Reason> {
    match params.strategy {
        InspectionStrategy::RectangularFeature => Ok(None),
        InspectionStrategy::Straightness => measured_edge(params, plate.assembly.stock.as_ref())
            .and_then(|edge| edge_along(plate, &edge))
            .map(Some)
            .ok_or_else(|| FlowReason::EdgeNotOnSetup.into()),
    }
}

/// An inspection of the setup run touch by touch: its parameters with the draft applied (held to
/// the ranges of the method on the setup's machine, started where the probe is) and its touches
/// from there (`inspection_run`), with the machine's slow feed and back-off. Each touch is sent
/// as its own command, so the machine reports its contact; it never sets a work offset. Refused for
/// an operation the setup does not hold or that is no inspection with an interactive run.
pub fn interactive_inspection(
    plate: &Setup,
    operation: &str,
    draft: &InteractiveDraft,
) -> Result<(InspectionParams, InspectionRun), Reason> {
    let Some(held) = plate.operations.iter().find(|item| item.id == operation) else {
        return Err("The operation no longer exists.".into());
    };
    let machine = definition_for_setup(plate)
        .ok_or(NO_DEFINITION)?
        .probing
        .as_ref()
        .ok_or("This machine does not probe.")?;
    let run = with_draft(held, draft, Some(machine), plate)?;
    let OperationSource::Probing(ProbingSource::Inspection(source)) = &run.source else {
        return Err(NOT_INTERACTIVE.into());
    };
    let params = source.params.clone();
    let along = run_direction(plate, &params)?;
    let touches = inspection_run(&params, along, &machine.nc.touch).ok_or(FlowReason::EdgeNotOnSetup)?;
    Ok((params, touches))
}

/// The program an interactive run of one of the setup's operations runs: the setup under its
/// setup, holding only that operation with the draft applied (held to
/// the ranges of the method on the setup's machine), neither suppressed nor stopping before it,
/// and its table only what it binds. The probe's tool change stays: a run while the probe is
/// loaded keeps it. Refused for an operation the setup does not hold or without such a run, and
/// with the first error compiling reports. `library` is the tool library the table refers to.
pub fn compile_interactive(
    plate: &Setup,
    operation: &str,
    draft: &InteractiveDraft,
    library: &[Tool],
) -> Result<CompiledSetup, Reason> {
    let Some(held) = plate.operations.iter().find(|item| item.id == operation) else {
        return Err("The operation no longer exists.".into());
    };
    let kit = definition_for_setup(plate).ok_or(NO_DEFINITION)?;
    let mut run = with_draft(held, draft, kit.probing.as_ref(), plate)?;
    run.suppressed = None;
    run.stop_before = false;
    let alone = prune_tools(Setup { operations: vec![run], ..plate.clone() });
    // From where the user brought the probe: no retract before the routine.
    let compiled = compile_setup_where_the_tool_is(&alone, library);
    if let Some(error) = compiled.diagnostics.iter().find(|diagnostic| diagnostic.severity == Severity::Error)
    {
        return Err(error.message.clone());
    }
    Ok(compiled)
}

/// A move of a touch-by-touch run's picture, with the probe `tool`.
fn touch_move(start: Point3, end: Point3, feed: Option<f64>, probing: bool, tool: f64) -> GCodeSegment {
    GCodeSegment {
        start,
        end,
        rapid: feed.is_none(),
        feed: feed.unwrap_or(RAPID_FEED),
        line: 0,
        tool,
        spindle: 0.0,
        probing,
        probe_point: None,
        routine: false,
        arc: false,
        machine: false,
        default_rate: None,
        status_tool: None,
        status_target: None,
        wait: None,
        work_offset: None,
    }
}

/// `at` moved `distance` along `direction`.
fn moved(at: Point3, direction: Point3, distance: f64) -> Point3 {
    [0, 1, 2].map(|axis| at[axis] + direction[axis] * distance)
}

/// An inspection's run touch by touch as the 3D view draws it, from `from` in the setup's program
/// coordinates: as the touches go one by one, each touch's search (its fast one; the slow one
/// repeats its end), the top's ending on the setup's stock top where that is below the start;
/// each side touch reached over its start at the travel height, down to its depth at its
/// approach feed, and back to its start after; a pocket's straight across from one start to the
/// next at the height it starts. Only a picture: the machine reports where each touch touched.
fn touches_preview(run: &InspectionRun, plate: &Setup, from: Point3, tool: f64) -> Vec<GCodeSegment> {
    let origin = plate.work_origin().map_or(0.0, |origin| origin[2]);
    let stock_top = plate.stock_box().map(|stock| stock.max[2] - origin);
    let mut moves = Vec::new();
    let mut at = from;
    let mut base = from[2];
    if let Some(top) = &run.top {
        let searched = moved(from, top.direction, top.distance);
        let end = match stock_top {
            Some(z) if z < from[2] && z > searched[2] => [from[0], from[1], z],
            _ => searched,
        };
        moves.push(touch_move(from, end, Some(top.fast_feed), true, tool));
        moves.push(touch_move(end, from, None, false, tool));
        base = end[2];
    }
    let travel = base + run.travel_z;
    for touch in &run.sides {
        let start = [from[0] + touch.start[0], from[1] + touch.start[1], base + touch.start[2]];
        if run.top.is_some() {
            let up = [at[0], at[1], at[2].max(travel)];
            let over = [start[0], start[1], up[2]];
            moves.push(touch_move(at, up, None, false, tool));
            moves.push(touch_move(up, over, None, false, tool));
            moves.push(touch_move(over, start, Some(touch.approach_feed), false, tool));
        } else {
            moves.push(touch_move(at, start, None, false, tool));
        }
        let end = moved(start, touch.direction, touch.distance);
        moves.push(touch_move(start, end, Some(touch.fast_feed), true, tool));
        moves.push(touch_move(end, start, None, false, tool));
        at = start;
    }
    if at[2] < travel {
        moves.push(touch_move(at, [at[0], at[1], travel], None, false, tool));
    }
    moves
}

/// The flow's run as the 3D view draws it, started where the probe's tip is now on the setup's
/// bed (`bed`, where the 3D view draws the tool) and holding the probe, as Run keeps it: an
/// inspection's touches one by one (`touches_preview`), which no program holds; otherwise
/// `compile_interactive`'s program with its machine's firmware moves (the routine's touches).
/// The moves are in the setup's program coordinates, as its toolpath's. Only a picture: the
/// machine moves by the program or the touches alone.
pub fn interactive_preview(
    plate: &Setup,
    operation: &str,
    draft: &InteractiveDraft,
    library: &[Tool],
    bed: Point3,
) -> Result<Vec<GCodeSegment>, Reason> {
    let held = plate.operations.iter().find(|item| item.id == operation);
    let plan = held.and_then(|held| interactive_plan(plate, held, library));
    let probe = plan.as_ref().and_then(|plan| plan.tool.as_ref()).map(|tool| tool.number);
    let resolved = plate.resolved();
    let wcs = plate
        .table()
        .and_then(|table| resolved.frame_in(&resolved.wcs()?, &table))
        .map_err(|problem| problem.to_string())?;
    let from = wcs.local(bed);
    if plan.as_ref().is_some_and(|plan| plan.mode == InteractiveMode::Touches) {
        let (_, run) = interactive_inspection(plate, operation, draft)?;
        return Ok(touches_preview(&run, plate, from, probe.map_or(0.0, |number| number as f64)));
    }
    let compiled = compile_interactive(plate, operation, draft, library)?;
    let kit = definition_for_setup(plate).ok_or(NO_DEFINITION)?;
    let Some(firmware) = kit.firmware.as_ref() else { return Ok(compiled.program.segments) };
    let mut setup = firmware_setup(plate, kit).map_err(|problem| problem.to_string())?;
    setup.start = Some(from);
    setup.tool = probe;
    let mut preview = firmware.preview(&setup);
    Ok(parse_gcode(&compiled.program.source, Some(&compiled.program.name), Some(preview.as_mut())).segments)
}
