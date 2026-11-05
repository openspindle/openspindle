//! An operation's source and parameters: what its editor shows (`OperationOutline::params`, for
//! the selected setup's operations), the editor's changes (`Edit::OperationParam`), the source as
//! a whole (`operation.source`), and Probing: the strategies it offers a setup
//! (`SetupOutline::probing`) and the operation it adds (`Edit::ProbingAdd`). The ranges,
//! labels and units come from the setup's machine's probing methods.

use openspindle_domain::compile::nc_unit::closing_park_codes;
use openspindle_domain::compile::toolpath_bounds::setup_work_area;
use openspindle_domain::machines::catalog::{NO_DEFINITION, definition_for_setup};
use openspindle_domain::models::composition::GeometryRef;
use openspindle_domain::operations::operation::{Operation, OperationSource, ProbingSource};
use openspindle_domain::probing::datum::{
    DatumChoice, datum_at_corner, datum_choices, datum_corner, datum_label, on_stock, placed_datum_issue,
};
use openspindle_domain::probing::interactive::{interactive_strategy, runs_touch_by_touch};
use openspindle_domain::probing::parameters::{ParameterSpec, SpecAxis, spec_issues};
use openspindle_domain::probing::picked_start::{with_inspected_edge, with_picked_edge, with_picked_start};
use openspindle_domain::probing::placement::{
    AnchorPlacement, ProbePlacement, ProbePositionPlacement, placement_anchors,
};
use openspindle_domain::probing::probe_choice::{
    default_probe, replaced_entry, shared_replacement, stranded_by, strategy_probes,
};
use openspindle_domain::probing::strategies::{
    forced_work_offset, method_for, method_reads, method_specs, new_probing_operation, runs_with,
    strategy_blocked, strategy_unsupported, with_override_wcs, with_strategy,
};
use openspindle_domain::probing::strategy::{MachineProbing, StrategyId, TaskReads, TaskSpecs};
use openspindle_domain::probing::tasks::grid::fit::fit_grid;
use openspindle_domain::probing::tasks::inspection::params::{
    InspectionParams, InspectionStrategy, RECTANGULAR_FEATURE_KINDS, STOCK_SIDES, inspection_fields,
    measured_edge, stock_edge,
};
use openspindle_domain::probing::tasks::origin::params::{
    OriginParams, OriginStrategy, PROBE_3D_AXES, PROBE_3D_CORNERS, finds_corner, origin_fields, probe_datum,
};
use openspindle_domain::probing::tasks::outline::params::OutlineTarget;
use openspindle_domain::probing::tasks::single_surface::fit::center_single_surface;
use openspindle_domain::setup::item_edges::item_edges;
use openspindle_domain::setup::machine::{anchors_from_device, is_added_anchor};
use openspindle_domain::setup::setup::{Setup, SetupTool};
use openspindle_domain::setup::snap_points::{SnapPoint, snap_points};
use openspindle_domain::tools::tool::{Tool, is_probe, probe_profile};
use openspindle_domain::tools::tool_table::bound_tools;
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_ports::{
    Axis, ChoiceKey, ChoiceTarget, DatumTargetOutline, Edit, LockReason, OperationId, OperationOutline,
    OperationParam, OutlineTargetKind, ParamChoice, ParamKey, ParamValue, ProbingOffer, Refusal, SetupId,
    SetupProbing, SnapPointOutline,
};

// ---------------------------------------------------------------------------------------------
// Edits

pub(crate) fn command(edit: &Edit, state: &WorkspaceState) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(match edit {
        Edit::OperationSource { setup: plate, operation, source, expected_revision } => {
            Ok(WorkspaceCommand::OperationSource {
                setup_id: plate.0.clone(),
                operation_id: operation.0.clone(),
                source: source.as_ref().clone(),
                expected_revision: *expected_revision,
            })
        }
        Edit::OperationParam { setup: plate, operation, key, value, expected_revision } => {
            let found = find(state, plate, operation);
            // A PCB operation's parameters are its editor's (edit/pcb.rs).
            if let Ok((_, found)) = &found
                && matches!(found.source, OperationSource::Pcb(_))
            {
                return None;
            }
            found.and_then(|(plate, operation)| {
                param_command(state, plate, operation, key, value, *expected_revision)
            })
        }
        Edit::ProbingAdd { setup: plate, strategy, operation } => {
            probing_add(state, plate, *strategy, operation)
        }
        _ => return None,
    })
}

fn find<'a>(
    state: &'a WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
) -> Result<(&'a Setup, &'a Operation), Refusal> {
    let plate = state
        .setups
        .iter()
        .find(|item| item.id == plate.0)
        .ok_or_else(|| Refusal::new("That setup is no longer in the project."))?;
    let operation = plate
        .operations
        .iter()
        .find(|item| item.id == operation.0)
        .ok_or_else(|| Refusal::new("That operation is no longer on the setup."))?;
    Ok((plate, operation))
}

fn source_command(
    plate: &Setup,
    operation: &Operation,
    source: OperationSource,
    expected_revision: Option<i64>,
) -> WorkspaceCommand {
    WorkspaceCommand::OperationSource {
        setup_id: plate.id.clone(),
        operation_id: operation.id.clone(),
        source,
        expected_revision,
    }
}

fn not_a_param() -> Refusal {
    Refusal::new("This operation has no such setting.")
}

fn number(value: &ParamValue) -> Result<f64, Refusal> {
    match value {
        ParamValue::Number(value) => Ok(*value),
        ParamValue::Integer(value) => Ok(*value as f64),
        _ => Err(Refusal::new("Enter a number.")),
    }
}

/// `value` within `spec`'s range, or the first reason it is not.
fn ranged(spec: &ParameterSpec, value: &ParamValue) -> Result<f64, Refusal> {
    let value = number(value)?;
    match spec_issues(spec, value).into_iter().next() {
        Some(issue) => Err(Refusal::new(issue)),
        None => Ok(value),
    }
}

fn choice(value: &ParamValue) -> Result<&ChoiceKey, Refusal> {
    match value {
        ParamValue::Choice(value) => Ok(value),
        _ => Err(not_a_param()),
    }
}

/// A choice of a corner, axes, a stock side or a feature.
fn target_choice(value: &ParamValue) -> Result<ChoiceTarget, Refusal> {
    match choice(value)? {
        ChoiceKey::Target(target) => Ok(*target),
        _ => Err(not_a_param()),
    }
}

/// A choice of a corner or edge of the setup.
fn geometry_choice(value: &ParamValue) -> Result<&GeometryRef, Refusal> {
    match choice(value)? {
        ChoiceKey::Geometry(geometry) => Ok(geometry),
        _ => Err(not_a_param()),
    }
}

fn flag(value: &ParamValue) -> Result<bool, Refusal> {
    match value {
        ParamValue::Bool(value) => Ok(*value),
        _ => Err(not_a_param()),
    }
}

fn apply(value: &ParamValue) -> Result<(), Refusal> {
    match value {
        ParamValue::Apply => Ok(()),
        _ => Err(not_a_param()),
    }
}

fn param_command(
    state: &WorkspaceState,
    plate: &Setup,
    operation: &Operation,
    key: &ParamKey,
    value: &ParamValue,
    expected_revision: Option<i64>,
) -> Result<WorkspaceCommand, Refusal> {
    match &operation.source {
        OperationSource::File(file) if *key == ParamKey::FilePark => {
            let mut next = file.clone();
            next.park = flag(value)?;
            Ok(source_command(plate, operation, OperationSource::File(next), expected_revision))
        }
        OperationSource::Probing(source) => {
            let machine =
                definition_for_setup(plate).and_then(|kit| kit.probing.as_ref()).ok_or_else(not_a_param)?;
            match key {
                ParamKey::ProbingStrategy => match choice(value)? {
                    ChoiceKey::Strategy(id) => {
                        change_strategy(plate, operation, source, *id, expected_revision)
                    }
                    _ => Err(not_a_param()),
                },
                ParamKey::ProbingProbe => match choice(value)? {
                    ChoiceKey::Tool(id) => {
                        change_probe(state, plate, operation, source, machine, id, expected_revision)
                    }
                    _ => Err(not_a_param()),
                },
                ParamKey::OriginCorner | ParamKey::OriginDatum
                    if matches!(source, ProbingSource::Origin(_)) =>
                {
                    let next = origin_datum_param(plate, source, key, value)?;
                    Ok(source_command(plate, operation, OperationSource::Probing(next), expected_revision))
                }
                _ => {
                    let next = probing_param(plate, source, machine, key, value)?;
                    Ok(source_command(plate, operation, OperationSource::Probing(next), expected_revision))
                }
            }
        }
        _ => Err(not_a_param()),
    }
}

/// What an origin probing probes, chosen (`ParamKey::OriginDatum`, which sets the corner it
/// is), or its corner (`ParamKey::OriginCorner`, which moves a datum of its own to that corner
/// of the same stock or part): the two say the same corner.
fn origin_datum_param(
    plate: &Setup,
    source: &ProbingSource,
    key: &ParamKey,
    value: &ParamValue,
) -> Result<ProbingSource, Refusal> {
    let ProbingSource::Origin(origin) = source else { return Err(not_a_param()) };
    let (resolved, table) =
        (plate.resolved(), plate.table().map_err(|problem| Refusal::new(problem.to_string()))?);
    let held = &origin.params;
    let params = match key {
        ParamKey::OriginCorner => {
            let ChoiceTarget::Corner(corner) = target_choice(value)? else { return Err(not_a_param()) };
            OriginParams {
                corner,
                datum: held.datum.as_ref().map(|datum| datum_at_corner(&resolved, &table, datum, corner)),
                ..held.clone()
            }
        }
        _ => {
            let datum = geometry_choice(value)?.clone();
            if let Some(issue) = placed_datum_issue(&resolved, &table, held.strategy, &datum) {
                return Err(Refusal::new(issue));
            }
            let offered =
                datum_choices(&resolved, &table, held.strategy).iter().any(|offered| offered.datum == datum);
            if !offered {
                return Err(Refusal::new(if on_stock(&datum, plate.assembly.stock.as_ref()) {
                    "The setup has no stock."
                } else {
                    "The setup does not place the part."
                }));
            }
            let corner = datum_corner(&resolved, &table, &datum).unwrap_or(held.corner);
            OriginParams { corner, datum: Some(datum), ..held.clone() }
        }
    };
    let mut next = origin.clone();
    next.params = params;
    Ok(ProbingSource::Origin(next))
}

/// Another strategy of the operation's task: its other parameters stay (`with_strategy`), and a
/// name that is still the strategy's label follows it.
fn change_strategy(
    plate: &Setup,
    operation: &Operation,
    source: &ProbingSource,
    next: StrategyId,
    expected_revision: Option<i64>,
) -> Result<WorkspaceCommand, Refusal> {
    let next_source = with_strategy(source, next).ok_or_else(not_a_param)?;
    let mut commands =
        vec![source_command(plate, operation, OperationSource::Probing(next_source), expected_revision)];
    if operation.name == source.strategy().label() {
        commands.push(WorkspaceCommand::OperationRename {
            setup_id: plate.id.clone(),
            operation_id: operation.id.clone(),
            name: next.label().to_owned(),
        });
    }
    Ok(batch(commands))
}

/// Another library probe for the operation: in the number the machine's firmware needs it in,
/// replacing what the setup's table holds there for every operation that uses it.
fn change_probe(
    state: &WorkspaceState,
    plate: &Setup,
    operation: &Operation,
    source: &ProbingSource,
    machine: &MachineProbing,
    tool_id: &str,
    expected_revision: Option<i64>,
) -> Result<WorkspaceCommand, Refusal> {
    let strategy = source.strategy();
    let tool = state
        .tools
        .iter()
        .find(|tool| tool.id == tool_id)
        .ok_or_else(|| Refusal::new("That probe is no longer in the tool library."))?;
    let profile = probe_profile(tool)
        .filter(|profile| runs_with(strategy, profile, machine))
        .ok_or_else(|| Refusal::new(format!("{} cannot perform {}.", tool.name, strategy.label())))?;
    let number = machine.slot(profile).unwrap_or(source.probe());
    let mut commands = Vec::new();
    if number != source.probe() {
        let mut next = source.clone();
        set_probe(&mut next, number);
        commands.push(source_command(plate, operation, OperationSource::Probing(next), expected_revision));
    }
    commands.push(WorkspaceCommand::OperationTools {
        setup_id: plate.id.clone(),
        operation_id: operation.id.clone(),
        tools: vec![(Some(number), tool.id.clone())],
    });
    Ok(batch(commands))
}

fn set_probe(source: &mut ProbingSource, number: i64) {
    match source {
        ProbingSource::Grid(source) => source.probe = number,
        ProbingSource::SingleSurface(source) => source.probe = number,
        ProbingSource::Outline(source) => source.probe = number,
        ProbingSource::Origin(source) => source.probe = number,
        ProbingSource::Inspection(source) => source.probe = number,
    }
}

fn batch(mut commands: Vec<WorkspaceCommand>) -> WorkspaceCommand {
    match commands.len() {
        1 => commands.remove(0),
        _ => WorkspaceCommand::Batch { commands },
    }
}

/// The source with one of its task's parameters changed, or an action of its editor applied.
fn probing_param(
    plate: &Setup,
    source: &ProbingSource,
    machine: &MachineProbing,
    key: &ParamKey,
    value: &ParamValue,
) -> Result<ProbingSource, Refusal> {
    let specs = method_specs(source, Some(machine), Some(plate)).ok_or_else(not_a_param)?;
    if *key == ParamKey::PlacementPick {
        return picked_start(plate, source, value);
    }
    if *key == ParamKey::SingleSurfaceOverrideWcs || *key == ParamKey::OriginOverrideWcs {
        let forced =
            method_for(source, machine, Some(plate)).and_then(|method| forced_work_offset(method, source));
        if let Some(reason) = forced {
            return Err(Refusal::new(reason));
        }
        return with_override_wcs(source, flag(value)?).ok_or_else(not_a_param);
    }
    if *key == ParamKey::OutlineEdges {
        let ParamValue::Edges(edges) = value else { return Err(not_a_param()) };
        return picked_edges_param(plate, source, edges);
    }
    let mut next = source.clone();
    match (&mut next, specs) {
        (ProbingSource::Grid(grid), TaskSpecs::Grid(specs)) => {
            let params = &mut grid.params;
            match key {
                ParamKey::GridWidth => params.size[0] = ranged(&specs.size[0], value)?,
                ParamKey::GridDepth => params.size[1] = ranged(&specs.size[1], value)?,
                ParamKey::GridColumns => params.points[0] = ranged(&specs.points[0], value)?.round() as i64,
                ParamKey::GridRows => params.points[1] = ranged(&specs.points[1], value)?.round() as i64,
                ParamKey::GridClearance => params.clearance = ranged(&specs.clearance, value)?,
                ParamKey::GridReview => params.review_after_probe = flag(value)?,
                ParamKey::GridFit => {
                    apply(value)?;
                    let found = setup_work_area(plate).map_err(Refusal::new)?;
                    let anchors = placement_anchors(plate);
                    let fitted = fit_grid(&found.area, &anchors, &params.placement, None, &specs);
                    params.size = fitted.size;
                    params.placement = fitted.placement;
                }
                _ => params.placement = placement_param(plate, &params.placement, false, key, value)?,
            }
        }
        (ProbingSource::SingleSurface(touch), TaskSpecs::SingleSurface(specs)) => {
            let params = &mut touch.params;
            match key {
                ParamKey::SingleSurfaceProbeTravel => {
                    params.probe_travel = ranged(&specs.probe_travel, value)?
                }
                ParamKey::SingleSurfaceClearance => params.clearance = ranged(&specs.clearance, value)?,
                ParamKey::SingleSurfaceCenter => {
                    apply(value)?;
                    let found = setup_work_area(plate).map_err(Refusal::new)?;
                    let anchors = placement_anchors(plate);
                    let placement = center_single_surface(&found.area, &anchors, &params.placement, None)
                        .ok_or_else(|| Refusal::new(CENTER_NEEDS_ANCHORS))?;
                    params.placement = ProbePlacement::Anchor(placement);
                }
                _ => params.placement = placement_param(plate, &params.placement, false, key, value)?,
            }
        }
        (ProbingSource::Outline(outline), TaskSpecs::Outline(specs)) => {
            let params = &mut outline.params;
            let traced = match &params.target {
                Some(OutlineTarget::Edges { edges }) => edges.clone(),
                _ => Vec::new(),
            };
            match key {
                ParamKey::OutlineTravelZ => params.travel_z = ranged(&specs.travel_z, value)?,
                ParamKey::OutlineFeed => params.feed = ranged(&specs.feed, value)?,
                ParamKey::OutlinePause => params.pause_after_scan = flag(value)?,
                ParamKey::OutlineTarget => {
                    params.target = Some(match choice(value)? {
                        ChoiceKey::OutlineTarget(OutlineTargetKind::Edges) => {
                            OutlineTarget::Edges { edges: traced }
                        }
                        ChoiceKey::OutlineTarget(OutlineTargetKind::Toolpath) => OutlineTarget::Toolpath {},
                        _ => return Err(not_a_param()),
                    })
                }
                ParamKey::OutlineStockOutline => {
                    apply(value)?;
                    let Some(stock) = plate.assembly.stock.as_ref().filter(|_| plate.stock().is_some())
                    else {
                        return Err(Refusal::new(NO_STOCK));
                    };
                    let edges = STOCK_SIDES.iter().map(|side| stock_edge(stock, *side)).collect();
                    params.target = Some(OutlineTarget::Edges { edges });
                }
                ParamKey::OutlineEdge(index) => {
                    apply(value)?;
                    let removed = traced.get(*index).ok_or_else(not_a_param)?;
                    let kept = traced.iter().filter(|edge| *edge != removed).cloned().collect();
                    params.target = Some(OutlineTarget::Edges { edges: kept });
                }
                _ => return Err(not_a_param()),
            }
        }
        (ProbingSource::Origin(origin), TaskSpecs::Origin(specs)) => {
            let params = &mut origin.params;
            // The corner and what it probes: `origin_datum_param`.
            match key {
                ParamKey::OriginAxes => {
                    let ChoiceTarget::Axes(axes) = target_choice(value)? else { return Err(not_a_param()) };
                    params.axes = axes;
                }
                ParamKey::OriginDistanceX => params.distance[0] = ranged(&specs.distance[0], value)?,
                ParamKey::OriginDistanceY => params.distance[1] = ranged(&specs.distance[1], value)?,
                ParamKey::OriginDepth => params.depth = ranged(&specs.depth, value)?,
                _ => params.placement = placement_param(plate, &params.placement, true, key, value)?,
            }
        }
        (ProbingSource::Inspection(inspection), TaskSpecs::Inspection(specs)) => {
            if *key == ParamKey::InspectionEdge {
                let edge = inspected_edge_of(plate, value)?;
                return with_inspected_edge(source, plate, &edge).ok_or_else(not_a_param);
            }
            let params = &mut inspection.params;
            match key {
                ParamKey::InspectionFeature => {
                    let ChoiceTarget::Feature(feature) = target_choice(value)? else {
                        return Err(not_a_param());
                    };
                    params.feature = feature;
                }
                ParamKey::InspectionPoints => params.points = ranged(&specs.points, value)?.round() as i64,
                ParamKey::InspectionSpan => params.span = ranged(&specs.span, value)?,
                ParamKey::InspectionSizeX => params.size[0] = ranged(&specs.size[0], value)?,
                ParamKey::InspectionSizeY => params.size[1] = ranged(&specs.size[1], value)?,
                ParamKey::InspectionPointsPerSide => {
                    params.points_per_side = ranged(&specs.points_per_side, value)?.round() as i64
                }
                ParamKey::InspectionDepth => params.depth = ranged(&specs.depth, value)?,
                ParamKey::InspectionApproach => params.approach = ranged(&specs.approach, value)?,
                ParamKey::InspectionOvertravel => params.overtravel = ranged(&specs.overtravel, value)?,
                ParamKey::InspectionFeed => params.feed = ranged(&specs.feed, value)?,
                ParamKey::InspectionProbeTravel => params.probe_travel = ranged(&specs.probe_travel, value)?,
                ParamKey::InspectionClearance => params.clearance = ranged(&specs.clearance, value)?,
                ParamKey::InspectionTolerance => {
                    params.tolerance = match value {
                        ParamValue::Unset => None,
                        other => Some(ranged(&specs.tolerance, other)?),
                    }
                }
                _ => params.placement = placement_param(plate, &params.placement, true, key, value)?,
            }
        }
        _ => return Err(not_a_param()),
    }
    Ok(next)
}

/// The edge a straightness inspection is set to measure: one of the setup's edges by its key, or
/// the one picked in the 3D view; a side of the stock by its key even while the setup has none.
fn inspected_edge_of(plate: &Setup, value: &ParamValue) -> Result<GeometryRef, Refusal> {
    if let ParamValue::Edges(edges) = value {
        let [edge]: [GeometryRef; 1] =
            named_edges(plate, edges)?.try_into().map_err(|_| Refusal::new("Pick one edge."))?;
        return Ok(edge);
    }
    let key = geometry_choice(value)?;
    item_edges(plate)
        .into_iter()
        .map(|edge| edge.r#ref)
        .chain(
            plate
                .assembly
                .stock
                .iter()
                .flat_map(|stock| STOCK_SIDES.iter().map(|side| stock_edge(stock, *side))),
        )
        .find(|edge| edge == key)
        .ok_or_else(|| Refusal::new("That edge is no longer on the setup."))
}

/// The edges `picked` names, each one of the setup's (`item_edges`).
fn named_edges(plate: &Setup, picked: &[GeometryRef]) -> Result<Vec<GeometryRef>, Refusal> {
    let edges = item_edges(plate);
    picked
        .iter()
        .map(|edge| match edges.iter().any(|item| item.r#ref == *edge) {
            true => Ok(edge.clone()),
            false => Err(Refusal::new("That edge is no longer on the setup.")),
        })
        .collect()
}

/// The traced edges as `named` has them, in the order they were traced and then named; traced
/// edges no index can name (a missing item's) stay.
fn picked_edges(
    plate: &Setup,
    traced: &[GeometryRef],
    named: &[GeometryRef],
) -> Result<Vec<GeometryRef>, Refusal> {
    let edges = item_edges(plate);
    let present = |edge: &GeometryRef| edges.iter().any(|item| item.r#ref == *edge);
    let mut picked: Vec<GeometryRef> =
        traced.iter().filter(|edge| !present(edge) || named.contains(edge)).cloned().collect();
    for edge in named {
        if !picked.contains(edge) {
            picked.push(edge.clone());
        }
    }
    let target = OutlineTarget::Edges { edges: picked };
    if let Some(issue) = target.issues().into_iter().next() {
        return Err(Refusal::new(issue));
    }
    match target {
        OutlineTarget::Edges { edges } => Ok(edges),
        OutlineTarget::Toolpath {} => Ok(Vec::new()),
    }
}

/// The operation started at a point picked on its setup's bed (the domain's
/// `with_picked_start`): a touch-off touches there, a grid starts there, and 3D probing starts
/// where its routine is best started from what it finds there; a corner routine picked on a
/// corner target of its kind finds that corner. A snapped pick is at its target's own position,
/// which finds the target again. An outline starts nowhere.
fn picked_start(plate: &Setup, source: &ProbingSource, value: &ParamValue) -> Result<ProbingSource, Refusal> {
    let ParamValue::Point(point) = value else { return Err(not_a_param()) };
    if matches!(source, ProbingSource::Outline(_)) {
        return Err(Refusal::new("An outline trace starts from its edges: pick edges instead."));
    }
    let targets = targets_of(plate, source);
    let target = targets
        .iter()
        .find(|target| (0..3).all(|axis| (target.position[axis] - point[axis]).abs() <= SNAPPED));
    let next =
        with_picked_start(source, plate, *point, target).ok_or_else(|| Refusal::new(PICK_NEEDS_ANCHORS))?;
    match placement_of(&next).and_then(|placement| placement.issues().into_iter().next()) {
        Some(issue) => Err(Refusal::new(issue)),
        None => Ok(next),
    }
}

/// How near a picked point is to a target's position for the pick to be of that target, mm: a
/// snapped pick sends the position as it is.
const SNAPPED: f64 = 1e-6;

/// The points a start picked for the operation snaps to (the domain's `snap_points`): those its
/// strategy offers on the setup's assembly.
fn targets_of(plate: &Setup, source: &ProbingSource) -> Vec<SnapPoint> {
    snap_points(plate, source.strategy())
}

/// Where the operation starts; None for an outline, which starts from its edges.
fn placement_of(source: &ProbingSource) -> Option<&ProbePlacement> {
    match source {
        ProbingSource::Grid(source) => Some(&source.params.placement),
        ProbingSource::SingleSurface(source) => Some(&source.params.placement),
        ProbingSource::Origin(source) => Some(&source.params.placement),
        ProbingSource::Inspection(source) => Some(&source.params.placement),
        ProbingSource::Outline(_) => None,
    }
}

/// What the operation can be picked to probe: an outside corner's corners and edges of the stock
/// and part (`datum_choices`).
fn datum_choices_of(plate: &Setup, source: &ProbingSource) -> Vec<DatumChoice> {
    match source {
        ProbingSource::Origin(origin) => match plate.table() {
            Ok(table) => datum_choices(&plate.resolved(), &table, origin.params.strategy),
            Err(_) => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn datum_outline(choice: DatumChoice) -> DatumTargetOutline {
    DatumTargetOutline {
        value: ChoiceKey::Geometry(choice.datum.clone()),
        label: choice.label,
        position: choice.place.at,
        edge: choice.place.edge,
    }
}

fn snap_point_outline(target: SnapPoint) -> SnapPointOutline {
    SnapPointOutline { key: target.key, label: target.label, position: target.position, owner: target.owner }
}

/// The outline tracing the edges the indices name: one edge more or fewer than it traces is
/// that edge picked (the domain's `with_picked_edge`), any other list is taken as it is.
fn picked_edges_param(
    plate: &Setup,
    source: &ProbingSource,
    picked: &[GeometryRef],
) -> Result<ProbingSource, Refusal> {
    let ProbingSource::Outline(outline) = source else { return Err(not_a_param()) };
    let traced = match &outline.params.target {
        Some(OutlineTarget::Edges { edges }) => edges.clone(),
        _ => Vec::new(),
    };
    let named = named_edges(plate, picked)?;
    let edges = item_edges(plate);
    let present: Vec<&GeometryRef> =
        traced.iter().filter(|edge| edges.iter().any(|item| item.r#ref == **edge)).collect();
    let added: Vec<&GeometryRef> = named.iter().filter(|edge| !present.contains(edge)).collect();
    let dropped: Vec<&&GeometryRef> = present.iter().filter(|edge| !named.contains(**edge)).collect();
    let toggled = match (added.as_slice(), dropped.as_slice()) {
        ([edge], []) => Some(*edge),
        ([], [edge]) => Some(**edge),
        _ => None,
    };
    if let Some(edge) = toggled {
        return with_picked_edge(source, edge)
            .ok_or_else(|| Refusal::new("The trace follows as many edges as it can."));
    }
    let mut next = outline.clone();
    next.params.target = Some(OutlineTarget::Edges { edges: picked_edges(plate, &traced, &named)? });
    Ok(ProbingSource::Outline(next))
}

/// Where a probing operation starts, changed: its datum (the probe position or a stored
/// anchor, keeping X, Y and the height), its offset from the anchor, or, with `height`, the height
/// on the bed it comes down to (Unset clears it).
fn placement_param(
    plate: &Setup,
    placement: &ProbePlacement,
    height: bool,
    key: &ParamKey,
    value: &ParamValue,
) -> Result<ProbePlacement, Refusal> {
    let z = match placement {
        ProbePlacement::ProbePosition(placement) => placement.height,
        ProbePlacement::Anchor(placement) => placement.height,
    };
    let next = match (key, placement) {
        (ParamKey::PlacementReference, _) => {
            let reference = match choice(value)? {
                ChoiceKey::ProbePosition => None,
                ChoiceKey::Anchor(id) => Some(id),
                _ => return Err(not_a_param()),
            };
            if let Some(reference) = reference {
                if !placement_anchors(plate).iter().any(|anchor| anchor.id == *reference) {
                    return Err(Refusal::new("That anchor is not among the setup machine's anchors."));
                }
                let offset = match placement {
                    ProbePlacement::Anchor(placement) => placement.offset,
                    ProbePlacement::ProbePosition(_) => [0.0, 0.0],
                };
                ProbePlacement::Anchor(AnchorPlacement { anchor_id: reference.to_owned(), offset, height: z })
            } else {
                ProbePlacement::ProbePosition(ProbePositionPlacement { height: z, held: false })
            }
        }
        (ParamKey::PlacementX | ParamKey::PlacementY, ProbePlacement::Anchor(anchor)) => {
            let mut anchor = anchor.clone();
            anchor.offset[usize::from(*key == ParamKey::PlacementY)] = number(value)?;
            ProbePlacement::Anchor(anchor)
        }
        (ParamKey::PlacementZ, _) if height => {
            let height = match value {
                ParamValue::Unset => None,
                other => Some(number(other)?),
            };
            match placement {
                ProbePlacement::ProbePosition(_) => {
                    ProbePlacement::ProbePosition(ProbePositionPlacement { height, held: false })
                }
                ProbePlacement::Anchor(anchor) => {
                    ProbePlacement::Anchor(AnchorPlacement { height, ..anchor.clone() })
                }
            }
        }
        _ => return Err(not_a_param()),
    };
    match next.issues().into_iter().next() {
        Some(issue) => Err(Refusal::new(issue)),
        None => Ok(next),
    }
}

// ---------------------------------------------------------------------------------------------
// Probing: what it offers a setup, and the operation it adds

fn no_probing(plate: &Setup) -> String {
    match definition_for_setup(plate) {
        Some(kit) => format!("The {} has no probing.", kit.name),
        None => NO_DEFINITION.to_owned(),
    }
}

const NO_PROBE: &str = "The tool library has no probe.";
const NO_STOCK: &str = "The setup has no stock.";
const CENTER_NEEDS_ANCHORS: &str = "Centering needs the stored anchors of the setup's machine.";
const PICK_NEEDS_ANCHORS: &str = "The setup has no anchors to start from: read the machine's anchors.";

/// "<tool name> in T0": the tool a table entry holds, and its number.
fn entry_text(entry: &SetupTool, library: &[Tool]) -> String {
    let number = entry.number.map_or_else(String::new, |number| number.to_string());
    let tool = entry.tool_id.as_ref().and_then(|id| library.iter().find(|tool| tool.id == *id));
    match tool {
        Some(tool) => format!("{} in T{number}", tool.name),
        None => format!("T{number}"),
    }
}

/// "Outline trace cannot use it": the operations a replacement strands.
fn stranded_text(names: &[String]) -> Option<String> {
    (!names.is_empty()).then(|| format!("{} cannot use it.", names.join(", ")))
}

fn selected(plate: &Setup, state: &WorkspaceState) -> bool {
    state.selected_setup_id.as_deref() == Some(plate.id.as_str())
}

/// What Probing offers the setup, in the strategies' order; the selected
/// setup's only.
pub(crate) fn setup_probing(plate: &Setup, state: &WorkspaceState) -> SetupProbing {
    let library = state.tools.as_slice();
    let Some(machine) = definition_for_setup(plate).and_then(|kit| kit.probing.as_ref()) else {
        return SetupProbing { unavailable: Some(no_probing(plate)), strategies: Vec::new() };
    };
    let unavailable = (!library.iter().any(is_probe)).then(|| NO_PROBE.to_owned());
    // Why Probing cannot add to it, for every setup; its strategies for the selected setup.
    if !selected(plate, state) {
        return SetupProbing { unavailable, strategies: Vec::new() };
    }
    let strategies = StrategyId::ALL
        .into_iter()
        .map(|strategy| {
            let probes = strategy_probes(strategy, library, machine);
            let mut offer = ProbingOffer {
                id: strategy,
                name: strategy.label().to_owned(),
                description: strategy.description().to_owned(),
                task: strategy.task(),
                picture: None,
                tool: probes.first().map(|(tool, _)| tool.id.clone()),
                note: None,
                unavailable: None,
                interactive: interactive_strategy(strategy),
                run_unavailable: None,
            };
            if let Some(reason) = strategy_unsupported(strategy, machine) {
                offer.unavailable = Some(reason.clone());
                offer.run_unavailable = Some(reason);
                return offer;
            }
            // What blocks it in a job holds back a run that plays its program too, not one that
            // sends its touches one by one.
            if let Some(reason) = strategy_blocked(strategy, plate, machine) {
                offer.unavailable = Some(reason.clone());
                if !runs_touch_by_touch(strategy) {
                    offer.run_unavailable = Some(reason);
                    return offer;
                }
            }
            let Some(tool) = default_probe(strategy, plate, library, machine) else {
                let refused = probes.into_iter().find_map(|(_, refused)| refused);
                let reason = refused.unwrap_or_else(|| "The tool library has no probe for this.".to_owned());
                offer.unavailable = Some(reason.clone());
                offer.run_unavailable = Some(reason);
                return offer;
            };
            offer.tool = Some(tool.id.clone());
            offer.note = replaced_entry(plate, tool, machine).map(|entry| {
                let stranded = stranded_text(&stranded_by(plate, entry.number, tool, machine, None));
                let replaces = format!("Uses {}, which replaces {}.", tool.name, entry_text(entry, library));
                match stranded {
                    Some(stranded) => format!("{replaces} {stranded}"),
                    None => replaces,
                }
            });
            offer
        })
        .collect();
    SetupProbing { unavailable, strategies }
}

/// A new probing operation of `strategy` on the setup, as `id`, with the probe Probing picks for
/// it, which takes over the table entry the machine needs it in.
pub(crate) fn probing_add(
    state: &WorkspaceState,
    plate: &SetupId,
    strategy: StrategyId,
    id: &OperationId,
) -> Result<WorkspaceCommand, Refusal> {
    add_probing(state, plate, strategy, None, id, false)
}

/// A new probing operation of `strategy` on the setup, as `id`, for an interactive run of the
/// strategy alone (on a copy of the workspace): as `probing_add` makes it, also where a job is
/// blocked from running it but its run sends each touch on its own (`runs_touch_by_touch`), with
/// `probe` where the run was given one.
pub(crate) fn probing_run_add(
    state: &WorkspaceState,
    plate: &SetupId,
    strategy: StrategyId,
    probe: Option<&str>,
    id: &OperationId,
) -> Result<WorkspaceCommand, Refusal> {
    add_probing(state, plate, strategy, probe, id, true)
}

fn add_probing(
    state: &WorkspaceState,
    plate: &SetupId,
    strategy: StrategyId,
    probe: Option<&str>,
    id: &OperationId,
    run: bool,
) -> Result<WorkspaceCommand, Refusal> {
    let plate = state
        .setups
        .iter()
        .find(|item| item.id == plate.0)
        .ok_or_else(|| Refusal::new("That setup is no longer in the project."))?;
    let machine = definition_for_setup(plate)
        .and_then(|kit| kit.probing.as_ref())
        .ok_or_else(|| Refusal::new(no_probing(plate)))?;
    if let Some(reason) = strategy_unsupported(strategy, machine) {
        return Err(Refusal::new(reason));
    }
    if let Some(reason) = strategy_blocked(strategy, plate, machine)
        && !(run && runs_touch_by_touch(strategy))
    {
        return Err(Refusal::new(reason));
    }
    let library = state.tools.as_slice();
    let tool = match probe {
        Some(id) => strategy_probes(strategy, library, machine)
            .into_iter()
            .find(|(tool, refused)| tool.id == id && refused.is_none())
            .map(|(tool, _)| tool)
            .ok_or_else(|| Refusal::new("That probe cannot probe for this."))?,
        None => default_probe(strategy, plate, library, machine)
            .ok_or_else(|| Refusal::new("The tool library has no probe for this."))?,
    };
    let mut added = new_probing_operation(plate, tool, strategy, machine).map_err(Refusal::new)?;
    added.operation.id = id.0.clone();
    let mut commands = vec![WorkspaceCommand::OperationAdd {
        setup_id: plate.id.clone(),
        operation: added.operation,
        preferred_tools: Some(added.preferred_tools.into_iter().collect()),
        index: None,
    }];
    if let Some(entry) = replaced_entry(plate, tool, machine) {
        commands.push(WorkspaceCommand::OperationTools {
            setup_id: plate.id.clone(),
            operation_id: id.0.clone(),
            tools: vec![(entry.number, tool.id.clone())],
        });
    }
    Ok(batch(commands))
}

// ---------------------------------------------------------------------------------------------
// The editors' rows

/// An operation's outline with its strategy, and, on the selected setup, its editor's rows.
pub(crate) fn filled(
    mut outline: OperationOutline,
    plate: &Setup,
    operation: &Operation,
    state: &WorkspaceState,
) -> OperationOutline {
    if let OperationSource::Probing(source) = &operation.source {
        outline.strategy = Some(source.strategy());
    }
    if selected(plate, state) {
        outline.params = params(plate, operation, state);
        if let OperationSource::Probing(source) = &operation.source {
            outline.snap_points = targets_of(plate, source).into_iter().map(snap_point_outline).collect();
            outline.datum_targets = datum_choices_of(plate, source).into_iter().map(datum_outline).collect();
            // A picked start is kept from one of the setup's anchors (`with_picked_start`).
            let picks = !matches!(source, ProbingSource::Outline(_));
            if picks && placement_anchors(plate).is_empty() {
                outline.pick_start = Some(PICK_NEEDS_ANCHORS.to_owned());
            }
        }
    }
    outline
}

fn param(key: ParamKey, value: ParamValue) -> OperationParam {
    OperationParam {
        key,
        value,
        unit: None,
        axis: None,
        choices: Vec::new(),
        min: None,
        max: None,
        note: None,
        locked: None,
        optional: false,
    }
}

/// A choice the editor names by its value.
fn option(value: ChoiceKey) -> ParamChoice {
    ParamChoice { value, name: None, factory: false, unavailable: None, note: None }
}

/// A choice of something with a name of its own: a tool, an anchor, an edge of the setup.
fn named(value: ChoiceKey, name: impl Into<String>) -> ParamChoice {
    ParamChoice { name: Some(name.into()), ..option(value) }
}

fn axis(axis: SpecAxis) -> Axis {
    match axis {
        SpecAxis::X => Axis::X,
        SpecAxis::Y => Axis::Y,
        SpecAxis::Z => Axis::Z,
    }
}

/// A numeric row as its method's spec describes it.
fn spec_param(key: ParamKey, spec: &ParameterSpec, value: f64) -> OperationParam {
    let value = match spec.integer == Some(true) {
        true => ParamValue::Integer(value.round() as i64),
        false => ParamValue::Number(value),
    };
    OperationParam {
        unit: spec.unit.map(|unit| unit.as_str().to_owned()),
        axis: spec.axis.map(axis),
        min: Some(spec.min),
        max: Some(spec.max),
        note: spec.note.clone(),
        ..param(key, value)
    }
}

fn action(key: ParamKey, reason: Option<LockReason>) -> OperationParam {
    OperationParam { locked: reason, ..param(key, ParamValue::Apply) }
}

/// An operation's editor rows.
pub(crate) fn params(plate: &Setup, operation: &Operation, state: &WorkspaceState) -> Vec<OperationParam> {
    match &operation.source {
        OperationSource::File(file) => {
            let mut rows = Vec::new();
            if definition_for_setup(plate).and_then(|kit| closing_park_codes(&file.nc, kit)).is_some() {
                rows.push(param(ParamKey::FilePark, ParamValue::Bool(file.park)));
            }
            rows
        }
        OperationSource::Probing(source) => probing_params(plate, operation, source, state),
        _ => Vec::new(),
    }
}

/// The strategy and probe rows, then the task's, of a probing operation whose setup's machine has
/// a method for its strategy; without one, its kind alone (its diagnostic says why).
fn probing_params(
    plate: &Setup,
    operation: &Operation,
    source: &ProbingSource,
    state: &WorkspaceState,
) -> Vec<OperationParam> {
    let mut rows = Vec::new();
    let machine = definition_for_setup(plate).and_then(|kit| kit.probing.as_ref());
    let strategy = source.strategy();
    let Some(machine) = machine else { return rows };
    let Some(method) = method_for(source, machine, Some(plate)) else { return rows };
    let library = state.tools.as_slice();

    let strategies = StrategyId::ALL
        .into_iter()
        .filter(|item| item.task() == source.task() && strategy_unsupported(*item, machine).is_none())
        .map(|item| ParamChoice {
            unavailable: match item == strategy {
                true => None,
                false => strategy_blocked(item, plate, machine),
            },
            ..named(ChoiceKey::Strategy(item), item.label())
        })
        .collect();
    rows.push(OperationParam {
        choices: strategies,
        ..param(ParamKey::ProbingStrategy, ParamValue::Choice(ChoiceKey::Strategy(strategy)))
    });

    let tool_id = bound_tools(plate, operation).get(&Some(source.probe())).cloned();
    let tool = tool_id.as_ref().and_then(|id| library.iter().find(|tool| tool.id == *id));
    let probes: Vec<&Tool> = library
        .iter()
        .filter(|item| probe_profile(item).is_some_and(|profile| runs_with(strategy, profile, machine)))
        .collect();
    let mut choices = Vec::new();
    if let Some(tool) = tool.filter(|tool| !probes.iter().any(|probe| probe.id == tool.id)) {
        // The bound tool stays listed when the strategy cannot run with it, so the select names it.
        choices.push(ParamChoice {
            unavailable: Some(String::new()),
            ..named(ChoiceKey::Tool(tool.id.clone()), tool.name.clone())
        });
    }
    for probe in &probes {
        let note = shared_replacement(plate, operation, source, probe, machine).map(|(entry, others)| {
            let users = match others {
                1 => "1 other operation uses".to_owned(),
                others => format!("{others} other operations use"),
            };
            let replaces = format!("Replaces {}, which {users}.", entry_text(entry, library));
            let stranded =
                stranded_text(&stranded_by(plate, entry.number, probe, machine, Some(&operation.id)));
            match stranded {
                Some(stranded) => format!("{replaces} {stranded}"),
                None => replaces,
            }
        });
        choices.push(ParamChoice { note, ..named(ChoiceKey::Tool(probe.id.clone()), probe.name.clone()) });
    }
    rows.push(OperationParam {
        choices,
        ..param(
            ParamKey::ProbingProbe,
            tool_id.map_or(ParamValue::Unset, |id| ParamValue::Choice(ChoiceKey::Tool(id))),
        )
    });

    let anchors = placement_anchors(plate);
    let reads = method_reads(method, source, machine);
    let forced = forced_work_offset(method, source);
    match (source, method.parameters(machine)) {
        (ProbingSource::SingleSurface(touch), TaskSpecs::SingleSurface(specs)) => {
            let params = &touch.params;
            if !matches!(reads, Some(TaskReads::SingleSurface(reads)) if !reads.probe_travel) {
                rows.push(spec_param(
                    ParamKey::SingleSurfaceProbeTravel,
                    &specs.probe_travel,
                    params.probe_travel,
                ));
            }
            rows.push(spec_param(ParamKey::SingleSurfaceClearance, &specs.clearance, params.clearance));
            rows.push(override_row(ParamKey::SingleSurfaceOverrideWcs, params.override_wcs, forced));
            let reason = anchors.is_empty().then_some(LockReason::NoAnchors);
            rows.push(action(ParamKey::SingleSurfaceCenter, reason));
            placement_rows(&mut rows, plate, &params.placement, false);
        }
        (ProbingSource::Grid(grid), TaskSpecs::Grid(specs)) => {
            let params = &grid.params;
            rows.push(action(ParamKey::GridFit, None));
            rows.push(spec_param(ParamKey::GridWidth, &specs.size[0], params.size[0]));
            rows.push(spec_param(ParamKey::GridDepth, &specs.size[1], params.size[1]));
            rows.push(spec_param(ParamKey::GridColumns, &specs.points[0], params.points[0] as f64));
            rows.push(spec_param(ParamKey::GridRows, &specs.points[1], params.points[1] as f64));
            rows.push(spec_param(ParamKey::GridClearance, &specs.clearance, params.clearance));
            placement_rows(&mut rows, plate, &params.placement, false);
            rows.push(param(ParamKey::GridReview, ParamValue::Bool(params.review_after_probe)));
        }
        (ProbingSource::Outline(outline), TaskSpecs::Outline(specs)) => {
            let params = &outline.params;
            let traced = match &params.target {
                Some(OutlineTarget::Edges { edges }) => Some(edges.as_slice()),
                _ => None,
            };
            rows.push(OperationParam {
                choices: vec![
                    option(ChoiceKey::OutlineTarget(OutlineTargetKind::Toolpath)),
                    option(ChoiceKey::OutlineTarget(OutlineTargetKind::Edges)),
                ],
                ..param(
                    ParamKey::OutlineTarget,
                    ParamValue::Choice(ChoiceKey::OutlineTarget(match traced {
                        Some(_) => OutlineTargetKind::Edges,
                        None => OutlineTargetKind::Toolpath,
                    })),
                )
            });
            if let Some(traced) = traced {
                let edges = item_edges(plate);
                let held = traced
                    .iter()
                    .filter(|edge| edges.iter().any(|item| item.r#ref == **edge))
                    .cloned()
                    .collect();
                rows.push(param(ParamKey::OutlineEdges, ParamValue::Edges(held)));
                // Each traced edge, which Apply removes: the edge, on the setup or no longer.
                for (index, edge) in traced.iter().enumerate() {
                    rows.push(param(ParamKey::OutlineEdge(index), ParamValue::Edges(vec![edge.clone()])));
                }
                let reason = plate.stock().is_none().then_some(LockReason::NoStock);
                rows.push(action(ParamKey::OutlineStockOutline, reason));
            }
            rows.push(spec_param(ParamKey::OutlineTravelZ, &specs.travel_z, params.travel_z));
            rows.push(spec_param(ParamKey::OutlineFeed, &specs.feed, params.feed));
            rows.push(param(ParamKey::OutlinePause, ParamValue::Bool(params.pause_after_scan)));
        }
        (ProbingSource::Origin(origin), TaskSpecs::Origin(specs)) => {
            let params = &origin.params;
            if finds_corner(params.strategy) {
                rows.push(OperationParam {
                    choices: PROBE_3D_CORNERS
                        .iter()
                        .map(|corner| option(ChoiceKey::Target(ChoiceTarget::Corner(*corner))))
                        .collect(),
                    ..param(
                        ParamKey::OriginCorner,
                        ParamValue::Choice(ChoiceKey::Target(ChoiceTarget::Corner(params.corner))),
                    )
                });
                if params.strategy == OriginStrategy::OutsideCorner {
                    rows.push(datum_row(plate, params));
                }
            } else {
                rows.push(OperationParam {
                    choices: PROBE_3D_AXES
                        .iter()
                        .map(|axes| option(ChoiceKey::Target(ChoiceTarget::Axes(*axes))))
                        .collect(),
                    ..param(
                        ParamKey::OriginAxes,
                        ParamValue::Choice(ChoiceKey::Target(ChoiceTarget::Axes(params.axes))),
                    )
                });
            }
            let shown = origin_fields(params.strategy, params.axes);
            if shown.distance[0] {
                rows.push(spec_param(ParamKey::OriginDistanceX, &specs.distance[0], params.distance[0]));
            }
            if shown.distance[1] {
                rows.push(spec_param(ParamKey::OriginDistanceY, &specs.distance[1], params.distance[1]));
            }
            if shown.depth {
                rows.push(spec_param(ParamKey::OriginDepth, &specs.depth, params.depth));
            }
            rows.push(override_row(ParamKey::OriginOverrideWcs, params.override_wcs, forced));
            placement_rows(&mut rows, plate, &params.placement, true);
        }
        (ProbingSource::Inspection(inspection), TaskSpecs::Inspection(specs)) => {
            let params = &inspection.params;
            match params.strategy {
                InspectionStrategy::Straightness => rows.push(edge_row(plate, params)),
                InspectionStrategy::RectangularFeature => rows.push(OperationParam {
                    choices: RECTANGULAR_FEATURE_KINDS
                        .iter()
                        .map(|item| option(ChoiceKey::Target(ChoiceTarget::Feature(*item))))
                        .collect(),
                    ..param(
                        ParamKey::InspectionFeature,
                        ParamValue::Choice(ChoiceKey::Target(ChoiceTarget::Feature(params.feature))),
                    )
                }),
            }
            let shown = inspection_fields(params);
            if shown.points {
                rows.push(spec_param(ParamKey::InspectionPoints, &specs.points, params.points as f64));
            }
            if shown.span {
                rows.push(spec_param(ParamKey::InspectionSpan, &specs.span, params.span));
            }
            if shown.size[0] {
                rows.push(spec_param(ParamKey::InspectionSizeX, &specs.size[0], params.size[0]));
            }
            if shown.size[1] {
                rows.push(spec_param(ParamKey::InspectionSizeY, &specs.size[1], params.size[1]));
            }
            if shown.points_per_side {
                rows.push(spec_param(
                    ParamKey::InspectionPointsPerSide,
                    &specs.points_per_side,
                    params.points_per_side as f64,
                ));
            }
            if shown.depth {
                rows.push(spec_param(ParamKey::InspectionDepth, &specs.depth, params.depth));
            }
            if shown.approach {
                rows.push(spec_param(ParamKey::InspectionApproach, &specs.approach, params.approach));
            }
            if shown.overtravel {
                rows.push(spec_param(ParamKey::InspectionOvertravel, &specs.overtravel, params.overtravel));
            }
            if shown.feed {
                rows.push(spec_param(ParamKey::InspectionFeed, &specs.feed, params.feed));
            }
            if shown.probe_travel {
                rows.push(spec_param(
                    ParamKey::InspectionProbeTravel,
                    &specs.probe_travel,
                    params.probe_travel,
                ));
            }
            if shown.clearance {
                rows.push(spec_param(ParamKey::InspectionClearance, &specs.clearance, params.clearance));
            }
            if shown.tolerance {
                rows.push(OperationParam {
                    value: params.tolerance.map_or(ParamValue::Unset, ParamValue::Number),
                    optional: true,
                    ..spec_param(ParamKey::InspectionTolerance, &specs.tolerance, specs.tolerance.default)
                });
            }
            placement_rows(&mut rows, plate, &params.placement, true);
        }
        _ => {}
    }
    rows
}

/// Override WCS: ticked and locked with why where the method always writes the work offset
/// (`forced`).
fn override_row(key: ParamKey, on: bool, forced: Option<String>) -> OperationParam {
    let on = on || forced.is_some();
    OperationParam { locked: forced.map(LockReason::WorkOffsetForced), ..param(key, ParamValue::Bool(on)) }
}

/// The edge a straightness inspection measures: the stock's sides, and the edge it measures where
/// that is another (a fixture's, or one no longer on the setup).
fn edge_row(plate: &Setup, params: &InspectionParams) -> OperationParam {
    let edges = item_edges(plate);
    let stock = plate.assembly.stock.as_ref();
    let mut choices: Vec<ParamChoice> = stock
        .into_iter()
        .flat_map(|stock| STOCK_SIDES.iter().map(move |side| (*side, stock_edge(stock, *side))))
        .map(|(side, edge)| {
            let label = edges
                .iter()
                .find(|item| item.r#ref == edge)
                .map_or_else(|| format!("Stock · {}", side.as_str()), |item| item.label.clone());
            ParamChoice {
                unavailable: plate.stock().is_none().then(|| NO_STOCK.to_owned()),
                ..named(ChoiceKey::Geometry(edge), label)
            }
        })
        .collect();
    let current = measured_edge(params, stock).map(ChoiceKey::Geometry);
    if let Some(ChoiceKey::Geometry(edge)) =
        current.as_ref().filter(|value| !choices.iter().any(|choice| choice.value == **value))
    {
        match edges.iter().find(|item| item.r#ref == *edge) {
            Some(item) => choices.push(named(ChoiceKey::Geometry(edge.clone()), item.label.clone())),
            None => choices.push(ParamChoice {
                unavailable: Some("Not on this setup.".to_owned()),
                ..option(ChoiceKey::Geometry(edge.clone()))
            }),
        }
    }
    OperationParam {
        choices,
        ..param(ParamKey::InspectionEdge, current.map_or(ParamValue::Unset, ParamValue::Choice))
    }
}

/// What an outside corner probes, among the corners and edges the setup offers; the one it
/// probes stays among them, unavailable, where its stock or part is not on the setup.
fn datum_row(plate: &Setup, params: &OriginParams) -> OperationParam {
    let (resolved, table) = (plate.resolved(), plate.table().ok());
    let datum = probe_datum(params, plate.assembly.stock.as_ref());
    let mut choices: Vec<ParamChoice> = table
        .iter()
        .flat_map(|table| datum_choices(&resolved, table, params.strategy))
        .map(|choice| named(ChoiceKey::Geometry(choice.datum), choice.label))
        .collect();
    let value = datum.clone().map(ChoiceKey::Geometry);
    if let Some(datum) = datum
        && !choices.iter().any(|choice| Some(&choice.value) == value.as_ref())
    {
        choices.push(ParamChoice {
            unavailable: Some("Not on this setup.".to_owned()),
            ..named(ChoiceKey::Geometry(datum.clone()), datum_label(&resolved, table.as_ref(), &datum, None))
        });
    }
    OperationParam {
        choices,
        ..param(ParamKey::OriginDatum, value.map_or(ParamValue::Unset, ParamValue::Choice))
    }
}

/// Where it starts: the reference, then X and Y from an anchor, and with `height` the Z it comes
/// down to, which may stay empty.
fn placement_rows(rows: &mut Vec<OperationParam>, plate: &Setup, placement: &ProbePlacement, height: bool) {
    let factory = !anchors_from_device(&plate.assembly, &plate.source());
    let anchors = placement_anchors(plate);
    let reference = match placement {
        ProbePlacement::Anchor(anchor) => ChoiceKey::Anchor(anchor.anchor_id.clone()),
        ProbePlacement::ProbePosition(_) => ChoiceKey::ProbePosition,
    };
    let mut choices = vec![option(ChoiceKey::ProbePosition)];
    choices.extend(anchors.iter().map(|anchor| ParamChoice {
        // A machine's own anchor at its factory place; one its user added never is.
        factory: factory && !is_added_anchor(&plate.assembly, &anchor.id, &plate.source()),
        ..named(ChoiceKey::Anchor(anchor.id.clone()), anchor.name.clone())
    }));
    if let ChoiceKey::Anchor(id) = &reference
        && !anchors.iter().any(|anchor| anchor.id == *id)
    {
        choices.push(option(reference.clone()));
    }
    rows.push(OperationParam {
        choices,
        ..param(ParamKey::PlacementReference, ParamValue::Choice(reference))
    });
    let mm = |key: ParamKey, value: ParamValue, axis: Axis| OperationParam {
        unit: Some("mm".to_owned()),
        axis: Some(axis),
        ..param(key, value)
    };
    let z = match placement {
        ProbePlacement::Anchor(anchor) => {
            rows.push(mm(ParamKey::PlacementX, ParamValue::Number(anchor.offset[0]), Axis::X));
            rows.push(mm(ParamKey::PlacementY, ParamValue::Number(anchor.offset[1]), Axis::Y));
            anchor.height
        }
        ProbePlacement::ProbePosition(position) => position.height,
    };
    if height {
        rows.push(OperationParam {
            optional: true,
            ..mm(ParamKey::PlacementZ, z.map_or(ParamValue::Unset, ParamValue::Number), Axis::Z)
        });
    }
}
