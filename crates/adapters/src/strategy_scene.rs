//! What a probing strategy's picture shows: the operation it adds on a sample
//! setup, compiled and followed through its machine's firmware (the preview's own moves), with
//! where its probe starts, each touch's search as one move to where it touches, and what it
//! probes. Work coordinates, mm.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use openspindle_domain::compile::compile::compile_setup;
use openspindle_domain::diagnostics::Severity;
use openspindle_domain::machines::catalog::MACHINE_DEFINITIONS;
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::operations::operation::{Operation, OperationSource, ProbingSource};
use openspindle_domain::probing::placement::{AnchorPlacement, ProbePlacement};
use openspindle_domain::probing::strategies::new_probing_operation;
use openspindle_domain::probing::strategy::{MachineProbing, StrategyId};
use openspindle_domain::probing::tasks::inspection::params::{
    InspectionParams, InspectionStrategy, RectangularFeatureKind, measured_edge, stock_edge,
};
use openspindle_domain::probing::tasks::inspection::plan::{
    edge_along, inspected_edge, inspection_run, straightness_start,
};
use openspindle_domain::probing::tasks::origin::params::Probe3dCorner;
use openspindle_domain::setup::composition::SetupModels;
use openspindle_domain::setup::machine::setup_anchors;
use openspindle_domain::setup::setup::{AssemblyStart, Setup, create_setup, new_assembly};
use openspindle_domain::stock::stock::Stock;
use openspindle_domain::tools::tool::Tool;
use openspindle_domain::tools::tool_table::{BindOptions, bind_tools};
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_nc::gcode::{GCodeSegment, Point3};
use openspindle_ports::{ChoiceTarget, SceneMove, ScenePart, SceneTouch, StrategyPictureKey, StrategyScene};

use crate::machine_program::machine_program;

/// The sample's stock, width, depth and height: a block whose top front-left corner is the work
/// origin.
const STOCK: [f64; 3] = [40.0, 30.0, 10.0];

/// How high above the probed top the picture shows moves at most, mm: travel above is cut.
const SHOWN_ABOVE: f64 = 12.0;

/// How deep below the top an inside corner's step, a pocket and around a boss go, mm.
const WALL: f64 = 6.0;

/// How far in from the stock's edges the sample's height map probes, mm: on an edge it falls off.
const GRID_INSET: f64 = 2.0;

/// Where each strategy's probe starts, in work X and Y and above (or below) the stock top.
fn start_of(strategy: StrategyId) -> Point3 {
    match strategy {
        StrategyId::OutsideCorner | StrategyId::InsideCorner => [5.0, 5.0, 3.0],
        StrategyId::PocketCenter => [12.0, 12.0, -3.0],
        StrategyId::BossCenter => [12.0, 12.0, 3.0],
        StrategyId::SingleSurface => [12.0, 10.0, 5.0],
        StrategyId::HeightMap => [GRID_INSET, GRID_INSET, 2.0],
        StrategyId::OutlineTrace => [0.0, 0.0, 3.0],
        // Over the top, in from the middle of the front edge (`inspection_start` places it by
        // the edge measured).
        StrategyId::Straightness => [20.0, 5.0, 3.0],
        // Over the middle of a boss; a pocket's as far down in it.
        StrategyId::RectangularFeature => [20.0, 15.0, 3.0],
    }
}

/// The sample's boss and pocket in X and Y, centred on the stock's top.
const RECTANGLE_BOSS: [f64; 2] = [24.0, 16.0];
const RECTANGLE_POCKET: [f64; 2] = [20.0, 14.0];

/// Where an inspection of the sample starts, in work X and Y and above (or, in a pocket, below)
/// the stock top: a straightness inspection in from the middle of the edge it measures.
fn inspection_start(plate: &Setup, params: &InspectionParams, strategy: StrategyId) -> Point3 {
    let [x, y, z] = start_of(strategy);
    match params.strategy {
        InspectionStrategy::Straightness => {
            let edge = measured_edge(params, plate.assembly.stock.as_ref())
                .and_then(|edge| inspected_edge(plate, &edge));
            match (edge, plate.work_origin()) {
                (Some(edge), Ok([ox, oy, _])) => {
                    let [bx, by] = straightness_start(&edge, params.approach);
                    [bx - ox, by - oy, z]
                }
                _ => [x, y, z],
            }
        }
        InspectionStrategy::RectangularFeature => match params.feature {
            RectangularFeatureKind::Boss => [x, y, z],
            RectangularFeatureKind::Pocket => [x, y, -z],
        },
    }
}

/// A setup with the sample stock and its machine's factory anchors, with nothing on it yet.
fn sample_setup(kit: &'static MachineDefinition) -> Setup {
    let stock = Stock { name: "Sample".to_owned(), ..Stock::unspecified("strategy-sample", STOCK) };
    let stock = stock.model();
    let setup =
        new_assembly(AssemblyStart { definition: kit, machine: None, stock: Some(&stock), device_id: None });
    Setup { models: SetupModels(Arc::new(vec![stock])), ..create_setup(setup, Vec::new()) }
}

/// Whether a key's variant is one the strategy's interactive flow chooses: an outside corner's
/// corner, a centre's axes, a straightness inspection's side of the stock, a rectangle's boss or
/// pocket.
fn offers(strategy: StrategyId, variant: ChoiceTarget) -> bool {
    matches!(
        (strategy, variant),
        (StrategyId::OutsideCorner | StrategyId::InsideCorner, ChoiceTarget::Corner(_))
            | (StrategyId::PocketCenter | StrategyId::BossCenter, ChoiceTarget::Axes(_))
            | (StrategyId::Straightness, ChoiceTarget::Edge(_))
            | (StrategyId::RectangularFeature, ChoiceTarget::Feature(_))
    )
}

/// The strategy's operation on the setup, starting over the probed feature at its height (at
/// the variant's corner, edge or feature when given, else the front-left corner, the front edge
/// and a boss), and the T number its probe is selected by.
fn sample_operation(
    plate: &Setup,
    tool: &Tool,
    strategy: StrategyId,
    machine: &MachineProbing,
    variant: Option<ChoiceTarget>,
) -> Option<(Operation, i64)> {
    let mut operation = new_probing_operation(plate, tool, strategy, machine).ok()?.operation;
    let OperationSource::Probing(source) = &mut operation.source else { return None };
    let probe = source.probe();
    let corner = match variant {
        Some(ChoiceTarget::Corner(corner)) => Some(corner),
        _ => None,
    };
    if let (ProbingSource::Origin(origin), Some(corner)) = (&mut *source, corner) {
        origin.params.corner = corner;
    }
    if let (ProbingSource::Origin(origin), Some(ChoiceTarget::Axes(axes))) = (&mut *source, variant) {
        origin.params.axes = axes;
    }
    if let ProbingSource::Inspection(inspection) = &mut *source {
        let params = &mut inspection.params;
        match variant {
            Some(ChoiceTarget::Edge(side)) => {
                params.edge = plate.assembly.stock.as_ref().map(|stock| stock_edge(stock, side))
            }
            Some(ChoiceTarget::Feature(feature)) => params.feature = feature,
            _ => {}
        }
        params.size = match params.feature {
            RectangularFeatureKind::Boss => RECTANGLE_BOSS,
            RectangularFeatureKind::Pocket => RECTANGLE_POCKET,
        };
    }
    let Some(anchor) = setup_anchors(&plate.assembly, &plate.source()).into_iter().next() else {
        return Some((operation, probe));
    };
    let [mut x, mut y, z] = start_of(strategy);
    if matches!(corner, Some(Probe3dCorner::FrontRight | Probe3dCorner::BackRight)) {
        x = STOCK[0] - x;
    }
    if matches!(corner, Some(Probe3dCorner::BackLeft | Probe3dCorner::BackRight)) {
        y = STOCK[1] - y;
    }
    let [ox, oy, oz] = plate.work_origin().ok()?;
    let placement = ProbePlacement::Anchor(AnchorPlacement {
        anchor_id: anchor.id.clone(),
        offset: [ox + x, oy + y],
        height: Some(oz + z),
    });
    match source {
        ProbingSource::Grid(grid) => {
            grid.params.size = [STOCK[0] - 2.0 * GRID_INSET, STOCK[1] - 2.0 * GRID_INSET];
            grid.params.placement = placement;
        }
        ProbingSource::SingleSurface(touch) => touch.params.placement = placement,
        ProbingSource::Origin(origin) => origin.params.placement = placement,
        ProbingSource::Inspection(inspection) => {
            // Over its own start; only a pocket's comes down to a height, in it.
            let [x, y, z] = inspection_start(plate, &inspection.params, strategy);
            let pocket = inspection.params.strategy == InspectionStrategy::RectangularFeature
                && inspection.params.feature == RectangularFeatureKind::Pocket;
            inspection.params.placement = ProbePlacement::Anchor(AnchorPlacement {
                anchor_id: anchor.id.clone(),
                offset: [ox + x, oy + y],
                height: pocket.then_some(oz + z),
            });
        }
        ProbingSource::Outline(_) => {}
    }
    Some((operation, probe))
}

/// Whether a line changes the tool (`M6`, after an optional block number and T word).
fn changes_tool(text: &str) -> bool {
    let rest = text.trim_start();
    let skip = |rest: &str, letter: char| -> String {
        let mut chars = rest.chars();
        match chars.next() {
            Some(first) if first.eq_ignore_ascii_case(&letter) => {
                let after = chars.as_str();
                let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                match digits {
                    0 => rest.to_owned(),
                    _ => after[digits..].trim_start().to_owned(),
                }
            }
            _ => rest.to_owned(),
        }
    };
    let rest = skip(&skip(rest, 'N'), 'T');
    let mut chars = rest.chars();
    if !chars.next().is_some_and(|c| c.eq_ignore_ascii_case(&'M')) {
        return false;
    }
    let number = chars.as_str().trim_start_matches('0');
    number.starts_with('6') && !number[1..].starts_with(|c: char| c.is_ascii_digit())
}

fn distance(a: Point3, b: Point3) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A point as the picture shows it: no higher than `ceiling`.
fn cut([x, y, z]: Point3, ceiling: f64) -> Point3 {
    [x, y, z.min(ceiling)]
}

/// A move as the picture shows it: its ends cut to `ceiling`.
fn shown(segment: &GCodeSegment, ceiling: f64) -> SceneMove {
    SceneMove {
        start: cut(segment.start, ceiling),
        end: cut(segment.end, ceiling),
        probing: segment.probing,
        rapid: segment.rapid,
    }
}

/// A side touch: where the probe stopped, and the way it moved, in X and Y.
struct Side {
    contact: Point3,
    direction: [f64; 2],
}

/// What a strategy probes, from where its touches land: the sample's stock, with the walls of an
/// inside corner, the bore of a pocket or a boss where the side touches meet them. The firmware
/// touches where a routine expects the feature to be, so the feature is drawn there.
fn scene_parts(
    strategy: StrategyId,
    min: Point3,
    max: Point3,
    sides: &[Side],
    start: Point3,
    ball: f64,
) -> Vec<ScenePart> {
    let top = max[2];
    let floor = top - WALL;
    match strategy {
        StrategyId::InsideCorner => {
            // The top it starts on is the step's, which it touches first; the corner is where
            // the step goes down beyond it, which it probes back towards: each wall stands on
            // the side its touch moves to, from the stock's edge to where the touch meets it.
            let wall = |index: usize| {
                let side = sides.iter().find(|side| side.direction[index] != 0.0)?;
                let at = side.contact[index] + side.direction[index] * ball;
                Some(match side.direction[index] < 0.0 {
                    true => ((min[index], at), (at, max[index])),
                    false => ((at, max[index]), (min[index], at)),
                })
            };
            let (Some((x_wall, x_rest)), Some((y_wall, _))) = (wall(0), wall(1)) else {
                return vec![ScenePart::Box { min, max }];
            };
            vec![
                ScenePart::Box { min, max: [max[0], max[1], floor] },
                ScenePart::Box { min: [x_wall.0, min[1], floor], max: [x_wall.1, max[1], top] },
                ScenePart::Box { min: [x_rest.0, y_wall.0, floor], max: [x_rest.1, y_wall.1, top] },
            ]
        }
        StrategyId::PocketCenter | StrategyId::BossCenter => {
            let reach =
                sides.iter().map(|side| distance(side.contact, start)).reduce(f64::max).unwrap_or(5.0);
            let center = [start[0], start[1]];
            match strategy {
                StrategyId::PocketCenter => {
                    vec![ScenePart::Bore { min, max, center, radius: reach + ball, floor }]
                }
                _ => vec![
                    ScenePart::Box { min, max: [max[0], max[1], floor] },
                    ScenePart::Cylinder { center, radius: reach - ball, bottom: floor, top },
                ],
            }
        }
        StrategyId::RectangularFeature => rectangle_parts(min, max, sides, start, ball, floor),
        _ => vec![ScenePart::Box { min, max }],
    }
}

/// A rectangle where its side touches meet it: a boss, touched towards where the probe started,
/// is a base below the floor and the boss raised on it; a pocket, touched away from it, a floor
/// and the four walls around it.
fn rectangle_parts(
    min: Point3,
    max: Point3,
    sides: &[Side],
    start: Point3,
    ball: f64,
    floor: f64,
) -> Vec<ScenePart> {
    let top = max[2];
    let surface = |axis: usize, sign: f64| {
        let found: Vec<f64> = sides
            .iter()
            .filter(|side| side.direction[axis] * sign > 0.5)
            .map(|side| side.contact[axis] + side.direction[axis] * ball)
            .collect();
        (!found.is_empty()).then(|| found.iter().sum::<f64>() / found.len() as f64)
    };
    let boss = sides.first().is_some_and(|side| {
        (side.contact[0] - start[0]) * side.direction[0] + (side.contact[1] - start[1]) * side.direction[1]
            < 0.0
    });
    // A boss's left side is touched moving +X, a pocket's left wall moving −X.
    let sign = if boss { 1.0 } else { -1.0 };
    let (Some(left), Some(right), Some(front), Some(back)) =
        (surface(0, sign), surface(0, -sign), surface(1, sign), surface(1, -sign))
    else {
        return vec![ScenePart::Box { min, max }];
    };
    let base = ScenePart::Box { min, max: [max[0], max[1], floor] };
    if boss {
        return vec![base, ScenePart::Box { min: [left, front, floor], max: [right, back, top] }];
    }
    vec![
        base,
        ScenePart::Box { min: [min[0], min[1], floor], max: [left, max[1], top] },
        ScenePart::Box { min: [right, min[1], floor], max: [max[0], max[1], top] },
        ScenePart::Box { min: [left, min[1], floor], max: [right, front, top] },
        ScenePart::Box { min: [left, back, floor], max: [right, max[1], top] },
    ]
}

/// An inspection's scene: its touches as the domain plans them (`inspection_run`, the moves a
/// played file and a streamed run both make) from its start on the sample, each searching to
/// where it meets the sample's nominal edge or sides. Drawn from the plan rather than compiled,
/// as a machine that runs inspection only interactively writes no NC for it.
fn inspection_scene(
    plate: &Setup,
    params: &InspectionParams,
    strategy: StrategyId,
    machine: &MachineProbing,
    tool: &Tool,
) -> Option<StrategyScene> {
    let [ox, oy, oz] = plate.work_origin().ok()?;
    let anchor = plate.stock_box()?.min;
    let min = [anchor[0] - ox, anchor[1] - oy, anchor[2] - oz];
    let max = [anchor[0] + STOCK[0] - ox, anchor[1] + STOCK[1] - oy, anchor[2] + STOCK[2] - oz];
    let top = max[2];
    let ceiling = top + SHOWN_ABOVE;
    let ball = tool.diameter.unwrap_or(2.0) / 2.0;
    let [sx, sy, sz] = inspection_start(plate, params, strategy);
    let start = [sx, sy, top + sz];
    let along =
        measured_edge(params, plate.assembly.stock.as_ref()).and_then(|edge| edge_along(plate, &edge));
    let run = inspection_run(params, along, &machine.nc.touch)?;
    let mut moves: Vec<SceneMove> = Vec::new();
    let mut searches: Vec<SceneMove> = Vec::new();
    let mut touches: Vec<SceneTouch> = Vec::new();
    let mut sides: Vec<Side> = Vec::new();
    let travel = |moves: &mut Vec<SceneMove>, from: Point3, to: Point3| {
        if distance(from, to) > 0.001 || (from[2] - to[2]).abs() > 0.001 {
            moves.push(SceneMove {
                start: cut(from, ceiling),
                end: cut(to, ceiling),
                probing: false,
                rapid: true,
            });
        }
    };
    let probed = |from: Point3, to: Point3| SceneMove {
        start: cut(from, ceiling),
        end: cut(to, ceiling),
        probing: true,
        rapid: false,
    };
    // The frame of the side touches: the top's contact, or the start of a pocket.
    let base = if run.top.is_some() { top } else { start[2] };
    let mut tip = start;
    if run.top.is_some() {
        let contact = [start[0], start[1], top];
        moves.push(probed(start, contact));
        searches.push(probed(start, contact));
        touches.push(SceneTouch { point: contact, normal: [0.0, 0.0, 1.0] });
        tip = contact;
    }
    let height = base + run.travel_z;
    for touch in &run.sides {
        let from = [start[0] + touch.start[0], start[1] + touch.start[1], base + touch.start[2]];
        let [dx, dy, _] = touch.direction;
        // Half its search reaches the nominal side; the ball's centre stops its radius short.
        let reach = touch.distance / 2.0 - ball;
        let end = [from[0] + dx * reach, from[1] + dy * reach, from[2]];
        let over = [from[0], from[1], height];
        travel(&mut moves, tip, [tip[0], tip[1], height]);
        travel(&mut moves, [tip[0], tip[1], height], over);
        travel(&mut moves, over, from);
        moves.push(probed(from, end));
        travel(&mut moves, end, from);
        tip = from;
        sides.push(Side { contact: end, direction: [dx, dy] });
        let contact = [end[0] + dx * ball, end[1] + dy * ball, end[2] + ball];
        searches.push(probed([from[0], from[1], from[2] + ball], contact));
        touches.push(SceneTouch { point: contact, normal: [-dx, -dy, 0.0] });
    }
    Some(StrategyScene {
        moves,
        searches,
        touches,
        tip: cut(start, ceiling),
        parts: scene_parts(strategy, min, max, &sides, start, ball),
    })
}

/// A strategy's scene on the key's machine definition's machine, probing with the key's library tool, at the
/// key's variant (an outside corner's corner). None where the machine definition has no probing, the strategy,
/// tool or variant is unknown, or the operation does not compile.
pub(crate) fn strategy_scene(state: &WorkspaceState, key: &StrategyPictureKey) -> Option<StrategyScene> {
    let kit = MACHINE_DEFINITIONS.iter().copied().find(|kit| kit.id == key.definition)?;
    let machine = kit.probing.as_ref()?;
    let strategy = key.strategy;
    let library = state.tools.as_slice();
    let tool = library.iter().find(|tool| tool.id == key.tool)?;
    let empty = sample_setup(kit);
    let variant = key.variant.filter(|variant| offers(strategy, *variant));
    if variant != key.variant {
        return None;
    }
    let (operation, probe) = sample_operation(&empty, tool, strategy, machine, variant)?;
    if let OperationSource::Probing(ProbingSource::Inspection(inspection)) = &operation.source {
        return inspection_scene(&empty, &inspection.params, strategy, machine, tool);
    }
    let preferred = BTreeMap::from([(Some(probe), tool.id.clone())]);
    let with = Setup { operations: vec![operation.clone()], ..empty };
    let bound = bind_tools(
        &with,
        &operation,
        &[Some(probe)],
        BindOptions { preferred: Some(&preferred), library: Some(library) },
    );
    let plate = Setup { operations: vec![bound.operation], ..bound.setup };
    let compiled = compile_setup(&plate, library);
    if compiled.diagnostics.iter().any(|diagnostic| diagnostic.severity == Severity::Error) {
        return None;
    }
    let program = &compiled.program;
    // A setup of one operation emits it as it is: all its lines are the operation's.
    let (first_line, last_line) =
        compiled.spans.first().map_or((1, program.lines.len()), |span| (span.start_line, span.end_line));
    let changes: HashSet<usize> = program
        .lines
        .iter()
        .enumerate()
        .filter(|(_, text)| changes_tool(text))
        .map(|(index, _)| index + 1)
        .collect();
    // From where its routine starts: past the tool change and the travel to the start.
    let moves: Vec<GCodeSegment> = machine_program(&plate, program)
        .into_iter()
        .filter(|segment| {
            (first_line..=last_line).contains(&segment.line)
                && !changes.contains(&segment.line)
                && !(segment.machine && segment.rapid)
        })
        .collect();
    // The probe starts where its first search does; a strategy that searches nowhere, where its
    // first move does.
    let first = moves.iter().find(|segment| segment.probing).or(moves.first())?;
    let [ox, oy, oz] = plate.work_origin().ok()?;
    let anchor = plate.stock_box()?.min;
    let min = [anchor[0] - ox, anchor[1] - oy, anchor[2] - oz];
    let max = [anchor[0] + STOCK[0] - ox, anchor[1] + STOCK[1] - oy, anchor[2] + STOCK[2] - oz];
    let ceiling = max[2] + SHOWN_ABOVE;
    let ball = tool.diameter.unwrap_or(2.0) / 2.0;
    let mut touches: Vec<SceneTouch> = Vec::new();
    let mut sides: Vec<Side> = Vec::new();
    // Each touch's search as one move to where it touches; the repeat, slower touches find the
    // same point and add none.
    let mut searches: Vec<SceneMove> = Vec::new();
    let mut touched = |from: Point3, point: Point3, normal: Point3| {
        let again = touches
            .iter()
            .any(|touch| distance(touch.point, point) < 0.05 && (touch.point[2] - point[2]).abs() < 0.05);
        if !again {
            touches.push(SceneTouch { point, normal });
            let start = cut(from, ceiling);
            searches.push(SceneMove { start, end: cut(point, ceiling), probing: true, rapid: false });
        }
    };
    let origin = first.start;
    for segment in moves.iter().filter(|segment| segment.probing) {
        let (start, end) = (segment.start, segment.end);
        let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
        let length = dx.hypot(dy);
        if length <= 0.01 {
            // Down onto a top: where the tip meets it.
            touched(start, end, [0.0, 0.0, 1.0]);
            continue;
        }
        let direction = [dx / length, dy / length];
        sides.push(Side { contact: end, direction });
        // Against a side: where the ball meets it, level with the ball's centre; from the
        // probe's start when the search runs on from it at its height (a pocket's second side),
        // else from where the search begins.
        let contact = [end[0] + direction[0] * ball, end[1] + direction[1] * ball, end[2] + ball];
        let (ax, ay) = (contact[0] - origin[0], contact[1] - origin[1]);
        let in_line = (origin[2] - start[2]).abs() < 0.01
            && (ax * direction[1] - ay * direction[0]).abs() < 0.01
            && ax * direction[0] + ay * direction[1] > 0.0;
        let [x, y, z] = if in_line { origin } else { start };
        touched([x, y, z + ball], contact, [-direction[0], -direction[1], 0.0]);
    }
    let tip = shown(first, ceiling).start;
    Some(StrategyScene {
        moves: moves.iter().map(|segment| shown(segment, ceiling)).collect(),
        searches,
        touches,
        tip,
        parts: scene_parts(strategy, min, max, &sides, first.start, ball),
    })
}
