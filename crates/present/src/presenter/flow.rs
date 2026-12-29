//! An interactive flow's bar and step panel (I3): its title and step, Cancel or Stop, the step's
//! contents from the flow's spec (the Device Tool, Coordinates and Jog cards, the tiles with
//! their strategy pictures, the parameters, the summary), and Back and Next as the app's step
//! machine allows them.

use openspindle_app::{AppState, Command, Flow, FlowCmd, FlowRun, PickMode, StepKind, availability};
use openspindle_ports::ParamKey;
use openspindle_ports::{Axis, ChoiceTarget, FlowResultKind, FlowSubject, ParamValue};

use super::inspection::{inspection_badge, inspection_rows};
use super::param_words::{self, choice_label, param_hint, param_label};
use super::reason_words::{lock_text, reason_text};
use super::{action, stop_action};
use crate::format::measurement;
use crate::icon::IconId;
use crate::image::{ImageKey, ImageVm};
use crate::vm::Availability;
use crate::vm::{
    AlertVm, ChoiceActionVm, FieldGroupVm, FieldKindVm, FieldVm, FlowBarVm, FlowOutcomeVm, FlowPanelVm,
    FlowRunVm, FlowStepVm, FlowVm, HeaderVm, LoadingVm, MediaVm, MoveToPicked, NumberFieldVm, NumberTarget,
    PickedVm, ReadingVm, Severity, StatusLineVm, StatusVm, SubmitVm, TextFieldVm, TextTarget, TileVm,
    ToggleVm, XyzRowVm, XyzVm,
};

/// What Override WCS does in a run, where it can be turned off.
const OVERRIDE_HINT: &str = "Set the G54 work offset to what the probing finds.";

/// The height above a picked point Move XYZ starts at, mm (design §9 5).
const PICKED_HEIGHT: f64 = 5.0;
/// The least of it, as the app's check for Move XYZ holds it (the user's 2 mm).
const LEAST_HEIGHT: f64 = 2.0;

/// The flow on show, on the Prepare page.
pub(super) fn vm(state: &AppState) -> Option<FlowVm> {
    let flow = state.prepare.flow.as_ref()?;
    let spec = &flow.spec;
    let kind = flow.step_kind()?;
    let running = flow.running();
    let end = match running {
        true => stop_action(state),
        false => action(state, "Cancel", flow_cmd(FlowCmd::Cancel)),
    };
    let step = StatusVm::Line(StatusLineVm::new(Severity::Info, step_title(spec, kind)));
    let bar = FlowBarVm { header: HeaderVm::new(spec.title.clone()).with_status(step), end, stop: running };
    Some(FlowVm { id: flow.id, bar, panel: panel(state, flow, kind) })
}

/// A step's title: "Select Probe", "Select Face" (what the choice sets: a corner, an edge's
/// face), "Move Probe", "Parameters", "Run".
fn step_title(spec: &openspindle_ports::InteractiveSpec, kind: StepKind) -> String {
    match (kind, spec.choices.first()) {
        (StepKind::Choose, Some(choice)) if matches!(choice.target, ChoiceTarget::Edge(_)) => {
            "Select Face".to_owned()
        }
        (StepKind::Choose, Some(choice)) => format!("Select {}", choice_kind(choice.target)),
        _ => step_label(kind).to_owned(),
    }
}

/// A step's name, as the flow's bar shows it.
fn step_label(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Tool => "Select Probe",
        StepKind::Choose => "Select Strategy",
        StepKind::Position => "Move Probe",
        StepKind::Parameters => "Parameters",
        StepKind::Run => "Run",
    }
}

/// What a choice sets, as the operation's parameter it sets is labelled.
fn choice_kind(target: ChoiceTarget) -> &'static str {
    match target {
        ChoiceTarget::Corner(_) => "Corner",
        ChoiceTarget::Axes(_) => "Axes",
        ChoiceTarget::Edge(_) => "Edge",
        ChoiceTarget::Feature(_) => "Feature",
    }
}

fn flow_cmd(cmd: FlowCmd) -> Command {
    Command::Flow(cmd)
}

fn panel(state: &AppState, flow: &Flow, kind: StepKind) -> FlowPanelVm {
    let started = matches!(flow.run, FlowRun::Running { .. } | FlowRun::Restoring(_) | FlowRun::Done(_));
    let back = (flow.step > 0 && !started).then(|| action(state, "Back", flow_cmd(FlowCmd::Back)));
    let (_, step) = match kind {
        StepKind::Tool => tool(state, flow),
        StepKind::Choose => {
            (None, FlowStepVm::Choose { tiles: tiles(state, flow), datum: datum(state, flow) })
        }
        StepKind::Position => (None, position(state, flow)),
        StepKind::Parameters => (None, FlowStepVm::Parameters(parameters(flow))),
        StepKind::Run => (None, FlowStepVm::Run(run(state, flow))),
    };
    let next = match (kind, &flow.run) {
        (StepKind::Run, FlowRun::Running { .. } | FlowRun::Restoring(_)) => None,
        (StepKind::Run, FlowRun::Done(_)) => Some(action(state, "Done", flow_cmd(FlowCmd::Cancel))),
        (StepKind::Run, _) => Some(action(state, "Run", flow_cmd(FlowCmd::Run)).with_icon(IconId::Play)),
        _ => Some(action(state, "Next", flow_cmd(FlowCmd::Next))),
    };
    let title = format!("Probing {}: {}", flow.spec.title, step_title(&flow.spec, kind));
    FlowPanelVm { title, description: step_description(state, flow, kind), step, back, next }
}

/// The flow's strategy: its own, or its operation's.
fn flow_strategy(state: &AppState, flow: &Flow) -> Option<openspindle_ports::StrategyId> {
    match &flow.subject {
        FlowSubject::Strategy { strategy, .. } => Some(*strategy),
        FlowSubject::Operation { setup, operation } => {
            let plate = state.workspace.outline.setup(setup)?;
            plate.operations.iter().find(|item| item.id == *operation)?.strategy
        }
    }
}

/// What a step asks of the user, under its title.
fn step_description(state: &AppState, flow: &Flow, kind: StepKind) -> Option<&'static str> {
    match kind {
        StepKind::Tool => {
            Some("Choose the probe the routine touches with: Next has the machine change to it.")
        }
        StepKind::Choose => choose_description(&flow.spec),
        StepKind::Position => position_description(state, flow),
        StepKind::Parameters => parameters_description(flow_strategy(state, flow)?),
        StepKind::Run => match flow.run {
            FlowRun::Idle | FlowRun::Compiling | FlowRun::Ready { .. } | FlowRun::Touches { .. } => Some(
                "Run moves the probe through the routine from where it is now; Stop stops the machine at once.",
            ),
            _ => None,
        },
    }
}

/// What the choice step sets.
fn choose_description(spec: &openspindle_ports::InteractiveSpec) -> Option<&'static str> {
    Some(match spec.choices.first()?.target {
        ChoiceTarget::Corner(_) => {
            "Choose the corner the routine finds, as seen from the front of the machine."
        }
        ChoiceTarget::Axes(_) => "Choose the axes the routine centers in.",
        ChoiceTarget::Edge(_) => "Choose the face of the stock whose edge the inspection measures.",
        ChoiceTarget::Feature(_) => "Choose whether the feature is a boss or a pocket.",
    })
}

/// What the strategy's parameters set, as its routine reads them.
fn parameters_description(strategy: openspindle_ports::StrategyId) -> Option<&'static str> {
    use openspindle_ports::StrategyId;
    Some(match strategy {
        StrategyId::OutsideCorner => {
            "Set how far the probe moves out past each side before it comes down and touches back, and how far below the top it touches the sides."
        }
        StrategyId::InsideCorner => {
            "Set how far the probe steps into the corner from where it starts, and how far below the top it touches the walls."
        }
        StrategyId::PocketCenter => {
            "Set how far the probe searches each way from where it is: past the walls, short of anything beyond them."
        }
        StrategyId::BossCenter => {
            "Set how far the probe moves out past the sides, more than half the boss plus the ball's radius, and how far below the top it touches them."
        }
        StrategyId::SingleSurface => {
            "Set how far the probe may search down before the machine stops, and how high it rises after the touch."
        }
        StrategyId::Straightness => {
            "Set how many points the inspection touches along the edge and over what span, how far below the top and in from the edge, and the tolerance the edge is held to."
        }
        StrategyId::RectangularFeature => {
            "Set the feature's expected size, the points touched on each side, how far below the top and past the sides it touches, and the tolerance its size is held to."
        }
        StrategyId::HeightMap | StrategyId::OutlineTrace => return None,
    })
}

/// Where the flow's routine expects the probe before it runs, as the Z1's firmware routines and
/// OpenSpindle's own touches start (ATCHandler's M480 routines, the touch-off, the inspections):
/// each touches from where the probe is. None for a strategy without an interactive run.
fn position_description(state: &AppState, flow: &Flow) -> Option<&'static str> {
    use openspindle_ports::{RectangularFeatureKind, StrategyId};
    let strategy = flow_strategy(state, flow)?;
    let pocket = matches!(
        flow.draft.choice.or(flow.spec.choice),
        Some(ChoiceTarget::Feature(RectangularFeatureKind::Pocket))
    );
    Some(match strategy {
        StrategyId::OutsideCorner => {
            "Carefully jog the probe over the stock, a few millimetres above its top and within Distance X and Distance Y of the corner. The routine touches the top first, then moves out past both sides and touches them from outside, Probe Depth below the top."
        }
        StrategyId::InsideCorner => {
            "Carefully jog the probe over the top of the walls, a few millimetres above it, outside the corner and about Distance X and Distance Y back from it. The routine touches the top first, then steps into the corner and touches both walls from inside, Probe Depth below the top."
        }
        StrategyId::PocketCenter => POCKET,
        StrategyId::BossCenter => BOSS,
        StrategyId::RectangularFeature if pocket => POCKET,
        StrategyId::RectangularFeature => BOSS,
        StrategyId::SingleSurface => {
            "Carefully jog the probe over the spot to touch, a few millimetres above it. The touch goes straight down from there."
        }
        StrategyId::Straightness => {
            "Carefully jog the probe over the stock near the middle of the edge to inspect, a few millimetres above its top and Approach in from the edge. The inspection touches the top first, then the edge's face along its length."
        }
        StrategyId::HeightMap | StrategyId::OutlineTrace => return None,
    })
}

/// Where a pocket's routine expects the probe: inside it, the ball below the rim.
const POCKET: &str = "Carefully jog the probe tip to roughly the center of the pocket, then down into it until the widest part of the ball is below the pocket rim, for an accurate reading. The routine touches the walls either side at that height, within Distance X and Distance Y.";

/// Where a boss's routine expects the probe: over it, above its top.
const BOSS: &str = "Carefully jog the probe over roughly the center of the boss, a few millimetres above its top. The routine touches the top first, then moves out past the sides and touches them from outside, Probe Depth below the top.";

// ---------------------------------------------------------------------------------------------
// Tool

/// Tool Selection: the tool the run needs as its tool card; Next loads it.
fn tool(state: &AppState, flow: &Flow) -> (Option<String>, FlowStepVm) {
    let (number, label) = flow.spec.tool.as_ref().map_or((-1, ""), |tool| (tool.number, tool.label.as_str()));
    let selection = super::device_tool::selection(state, number, label);
    (None, FlowStepVm::Tool(selection))
}

// ---------------------------------------------------------------------------------------------
// Choose

fn tiles(state: &AppState, flow: &Flow) -> Vec<TileVm> {
    let chosen = flow.draft.choice.or(flow.spec.choice);
    flow.spec
        .choices
        .iter()
        .map(|choice| {
            let scene =
                choice.picture.as_ref().and_then(|key| super::strategy_picture::of_key(state, key, true));
            let id = choice.target.id();
            let picture =
                ImageVm { key: ImageKey(format!("flow/{id}").into()), bytes: None, fallback: IconId::Axis3d };
            let choose = ChoiceActionVm {
                selected: chosen == Some(choice.target),
                action: action(
                    state,
                    param_words::target_label(choice.target),
                    flow_cmd(FlowCmd::Choose(choice.target)),
                ),
            };
            TileVm::new(format!("flow/{id}"), MediaVm::Scene { picture, scene }, choose)
        })
        .collect()
}

/// The subject operation's row of what it probes; None for an operation that names none.
fn datum_row<'a>(
    state: &'a AppState,
    subject: &FlowSubject,
) -> Option<&'a openspindle_ports::OperationParam> {
    let operation = subject_operation(state, subject)?;
    operation.params.iter().find(|row| row.key == ParamKey::OriginDatum)
}

/// The subject's operation as the outline has it; None for a strategy's run, which has none.
fn subject_operation<'a>(
    state: &'a AppState,
    subject: &FlowSubject,
) -> Option<&'a openspindle_ports::OperationOutline> {
    let plate = state.workspace.outline.setup(subject.setup())?;
    let operation = subject.operation()?;
    plate.operations.iter().find(|item| item.id == *operation)
}

/// The label of a choice row's value ("Stock · front-left corner").
fn chosen_label(row: &openspindle_ports::OperationParam) -> Option<String> {
    let ParamValue::Choice(value) = &row.value else { return None };
    row.choices.iter().find(|choice| choice.value == *value).map(choice_label)
}

/// What the operation probes, and Pick, which picks it in the 3D view.
fn datum(state: &AppState, flow: &Flow) -> Option<FieldVm> {
    let row = datum_row(state, &flow.subject)?;
    let plate = flow.subject.setup().clone();
    let mode = PickMode::Datum { setup: plate, operation: flow.subject.operation()?.clone() };
    let pick = super::picking::labelled(state, mode, "Pick", "Pick", None);
    let mut reading =
        ReadingVm::new(param_label(&row.key).to_owned(), chosen_label(row).unwrap_or_default(), "");
    reading.hint = param_hint(row);
    Some(FieldVm::new(FieldKindVm::Reading(reading)).with_end(pick))
}

/// What the run probes, as the operation names it ("Probes", "Stock · front-left corner").
fn probes_row(state: &AppState, flow: &Flow) -> Option<ReadingVm> {
    let row = datum_row(state, &flow.subject)?;
    Some(ReadingVm::new(param_label(&row.key).to_owned(), chosen_label(row)?, ""))
}

/// The chosen tile's label, and what it sets in the operation ("Corner", "Front left").
fn choice_row(state: &AppState, flow: &Flow) -> Option<ReadingVm> {
    let spec = &flow.spec;
    let choice = flow.draft.choice.or(spec.choice)?;
    let label = spec
        .choice_key
        .as_ref()
        .and_then(|key| operation_param_label(state, &flow.subject, key))
        .unwrap_or_else(|| choice_kind(choice).to_owned());
    Some(ReadingVm::new(label, param_words::target_label(choice), ""))
}

/// The label of the subject operation's parameter `key` ("Corner").
fn operation_param_label(
    state: &AppState,
    subject: &FlowSubject,
    key: &openspindle_ports::ParamKey,
) -> Option<String> {
    let operation = subject_operation(state, subject)?;
    operation.params.iter().find(|row| row.key == *key).map(|row| param_label(&row.key).to_owned())
}

// ---------------------------------------------------------------------------------------------
// Position

/// The Device Coordinates and Jog cards, Go to ending with Pick; and the picked point's confirm.
fn position(state: &AppState, flow: &Flow) -> FlowStepVm {
    let subject = &flow.subject;
    let mode = PickMode::Flow { setup: subject.setup().clone(), operation: subject.operation().cloned() };
    // Pressed while it picks, under the same short label.
    let pick = super::picking::labelled(state, mode, "Pick", "Pick", None);
    let mut jog = super::device_jog::vm(state);
    jog.pick = Some(pick);
    let planned = state.flow_start();
    jog.start = planned.map(|_| {
        action(state, "Start", flow_cmd(FlowCmd::PickStart)).with_tooltip("Pick the start position")
    });
    let start = planned.map(|start| ReadingVm::new("Start", axes(start.work), "mm"));
    FlowStepVm::Position {
        start,
        coordinates: super::device_coordinates::vm(state),
        jog,
        picked: flow.picked.map(|_| picked(state, flow.picked_machine)),
    }
}

/// The picked point as the Position card shows positions: in work coordinates (Work), by the
/// card's own offset between the machine's work and machine positions now, and in machine
/// coordinates (Machine); neither without its machine position.
fn picked(state: &AppState, machine: Option<[f64; 3]>) -> PickedVm {
    let telemetry = state.machine.snapshot.telemetry.as_ref();
    let offset =
        telemetry.and_then(|t| Some((t.machine?, t.work?))).map(|(m, w)| [m.x - w.x, m.y - w.y, m.z - w.z]);
    let work = machine.zip(offset).map(|(at, offset)| [0, 1, 2].map(|axis| at[axis] - offset[axis] + 0.0));
    let rows = [("Work", work), ("Machine", machine)]
        .into_iter()
        .filter_map(|(frame, at)| {
            Some(XyzRowVm { label: frame.to_owned(), value: XyzVm::of(at?), unit: None })
        })
        .collect();
    let height = NumberFieldVm::typed("Z Above the Point", Some(PICKED_HEIGHT))
        .with_hint(Some(PICKED_HEIGHT_HINT))
        .with_axis(Some(Axis::Z))
        .with_unit(Some("mm"))
        .with_range(Some((LEAST_HEIGHT, f64::MAX)))
        .with_problems(TOO_LOW, TOO_LOW);
    PickedVm {
        title: "Move to Picked Point",
        rows,
        height,
        move_xy: action(state, "Move XY", flow_cmd(FlowCmd::GoToPicked { z_offset: None })),
        move_xyz: SubmitVm::new("Move XYZ", move_xyz_availability(state), MoveToPicked),
        cancel: action(state, "Cancel", flow_cmd(FlowCmd::DropPicked)),
    }
}

/// What the height above a picked point is.
const PICKED_HEIGHT_HINT: &str = "The height above the picked point where Move XYZ stops.";
/// Why Move XYZ waits for a height of at least the least.
const TOO_LOW: &str = "Enter a height of at least 2 mm.";

/// Move XYZ's availability, as the app decides it at the starting height.
fn move_xyz_availability(state: &AppState) -> Availability {
    availability(state, &flow_cmd(FlowCmd::GoToPicked { z_offset: Some(PICKED_HEIGHT) })).into()
}

// ---------------------------------------------------------------------------------------------
// Parameters

/// The spec's number rows, at the flow's values, each committed to the flow.
fn parameters(flow: &Flow) -> Vec<FieldVm> {
    flow.spec
        .parameters
        .iter()
        .filter_map(|row| {
            let (value, integer) = match flow.value(&row.key)? {
                ParamValue::Number(value) => (Some(*value), false),
                ParamValue::Integer(value) => (Some(*value as f64), true),
                ParamValue::Unset if row.optional => (None, false),
                _ => return None,
            };
            let field = NumberFieldVm::new(
                param_label(&row.key).to_owned(),
                value,
                NumberTarget::Flow(row.key.clone()),
            )
            .with_key(row.key.text())
            .with_hint(param_hint(row))
            .with_axis(row.axis)
            .with_unit(row.unit.clone())
            .whole(integer)
            .optional(row.optional)
            .locked(row.locked.as_ref().map(lock_text));
            Some(FieldVm::new(FieldKindVm::Number(field)))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Run

fn run(state: &AppState, flow: &Flow) -> FlowRunVm {
    let spec = &flow.spec;
    let mut summary = Vec::new();
    if let Some(tool) = &spec.tool {
        summary.push(ReadingVm::new("Tool", format!("T{} · {}", tool.number, tool.label), ""));
    }
    summary.extend(choice_row(state, flow));
    summary.extend(probes_row(state, flow));
    summary.extend(parameter_rows(flow));
    let started = matches!(
        flow.run,
        FlowRun::Running { .. } | FlowRun::Restoring(_) | FlowRun::Touching(_) | FlowRun::Done(_)
    );
    let set_label = "Override WCS";
    let sets_zero = spec.result == FlowResultKind::WorkOffset;
    let set = action(state, set_label, flow_cmd(FlowCmd::SetWorkOffset(!flow.set_work_offset)));
    let known = state.machine.snapshot.telemetry.as_ref().and_then(|t| t.work_origin).is_some();
    let set_work_offset_hint = match (&spec.override_forced, known || !flow.set_work_offset) {
        (Some(forced), _) => forced.clone(),
        (None, true) => OVERRIDE_HINT.to_owned(),
        (None, false) => "The machine reports no G54 work offset to keep.".to_owned(),
    };
    let store =
        TextFieldVm::new("Save Position as", flow.store_as.clone().unwrap_or_default(), TextTarget::Store)
            .with_placeholder("Name of Position")
            .clearable()
            .locked(match (sets_zero, started) {
                (false, _) => Some("This run finds no position to store."),
                (true, true) => Some("The run has started."),
                (true, false) => None,
            });
    let set_work_offset = sets_zero.then(|| ToggleVm {
        hint: Some(set_work_offset_hint),
        label: set_label.to_owned(),
        on: Some(flow.set_work_offset),
        action: set,
    });
    let fields = std::iter::once(FieldVm::new(FieldKindVm::Text(store)))
        .chain(set_work_offset.map(|toggle| FieldVm::new(FieldKindVm::Check(toggle))))
        .collect();
    FlowRunVm {
        summary,
        fields: FieldGroupVm::new(fields),
        progress: match flow.run {
            FlowRun::Compiling => Some("Preparing the program…"),
            FlowRun::Running { .. } => Some("Running…"),
            FlowRun::Touching(_) => Some("Touching…"),
            FlowRun::Restoring(_) => Some("Putting the G54 work offset back…"),
            _ => None,
        }
        .map(LoadingVm::new),
        outcome: outcome(state, flow),
    }
}

/// The parameters as the run is compiled with them: "Distance X  20.000 mm".
fn parameter_rows(flow: &Flow) -> Vec<ReadingVm> {
    flow.spec
        .parameters
        .iter()
        .filter_map(|row| {
            let value = match flow.value(&row.key)? {
                ParamValue::Number(value) => measurement(*value),
                ParamValue::Integer(value) => value.to_string(),
                _ => return None,
            };
            Some(ReadingVm::new(
                param_label(&row.key).to_owned(),
                value,
                row.unit.clone().unwrap_or_default(),
            ))
        })
        .collect()
}

/// What the run found, by the tile chosen and what the choice sets ("Front left corner found");
/// "Point found" where it names neither.
fn found_title(flow: &Flow) -> String {
    let spec = &*flow.spec;
    let chosen = flow.draft.choice.or(spec.choice);
    let what = spec.choices.first().map(|choice| choice_kind(choice.target));
    match (chosen.map(param_words::target_label), what) {
        (Some(tile), Some(what)) => title_case(&format!("{tile} {what} found")),
        (None, Some(what)) => title_case(&format!("{what} found")),
        _ => "Point Found".to_owned(),
    }
}

/// `text` with each word starting in a capital.
fn title_case(text: &str) -> String {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
        })
        .collect();
    words.join(" ")
}

/// "X-100.000 Y-50.000 Z-20.000", machine coordinates.
fn axes([x, y, z]: [f64; 3]) -> String {
    format!("X{} Y{} Z{}", measurement(x), measurement(y), measurement(z))
}

/// Why the run failed or could not start: `title` over `reason`.
fn failed(title: &str, reason: &str) -> AlertVm {
    AlertVm::of(Severity::Error, Some(title.to_owned()), Some(reason.to_owned()))
}

/// What the run found, named by what it probes ("Front left corner found"), at its machine and
/// work coordinates; or why it failed.
fn outcome(state: &AppState, flow: &Flow) -> Option<FlowOutcomeVm> {
    let spec = &*flow.spec;
    match &flow.run {
        FlowRun::Refused(reason) => {
            Some(FlowOutcomeVm::Failed(Box::new(failed("Cannot Run", &reason_text(reason)))))
        }
        FlowRun::Done(Err(reason)) => {
            Some(FlowOutcomeVm::Failed(Box::new(failed("Run Failed", &reason_text(reason)))))
        }
        FlowRun::Done(Ok(found)) => {
            let point = found.work_offset.filter(|_| spec.result == FlowResultKind::WorkOffset);
            let inspection = found.inspection.as_ref().filter(|_| spec.result == FlowResultKind::Inspection);
            let title = match (point, inspection) {
                (Some(_), _) => found_title(flow),
                (None, Some(_)) => "Measured".to_owned(),
                (None, None) => "Done".to_owned(),
            };
            // The point in machine coordinates (MCS), and in work coordinates (WCS) from the G54
            // work offset the machine has now: where the run set it, or the one put back.
            let g54 = state.machine.snapshot.telemetry.as_ref().and_then(|t| t.work_origin);
            let coordinates = point.map_or_else(Vec::new, |at| {
                let row =
                    |label: &str, at| XyzRowVm { label: label.to_owned(), value: XyzVm::of(at), unit: None };
                let mut rows = vec![row("MCS", at)];
                if let Some(g54) = g54 {
                    let g54 = [g54.x, g54.y, g54.z];
                    rows.push(row("WCS", [0, 1, 2].map(|axis| at[axis] - g54[axis] + 0.0)));
                }
                rows
            });
            let restored = match (&found.restored, point) {
                (Some(restored), _) => {
                    Some(restored.as_ref().map(|()| "G54 work offset kept.".to_owned()).map_err(reason_text))
                }
                (None, Some(_)) => Some(Ok("G54 work offset set.".to_owned())),
                (None, None) => None,
            };
            let mut rows = inspection.map(inspection_rows).unwrap_or_default();
            // A run that kept the work offset (Override WCS off): what it found against the plan.
            let kept = found.restored.is_some() && spec.result == FlowResultKind::WorkOffset;
            if let (true, Some(zero), Some(planned)) = (kept, found.work_offset, found.planned) {
                let off = [0, 1, 2].map(|axis| zero[axis] - planned[axis]);
                rows.push(ReadingVm::new("Planned", axes(planned), "mm"));
                rows.push(ReadingVm::new("Deviation", axes(off), "mm"));
            }
            let mut header = HeaderVm::new(title);
            if let Some(badge) = inspection.and_then(inspection_badge) {
                header = header.with_status(StatusVm::Badge(badge));
            }
            Some(FlowOutcomeVm::Found { header: Box::new(header), coordinates, restored, rows })
        }
        FlowRun::Idle
        | FlowRun::Compiling
        | FlowRun::Ready { .. }
        | FlowRun::Touches { .. }
        | FlowRun::Running { .. }
        | FlowRun::Restoring(_)
        | FlowRun::Touching(_) => None,
    }
}
