//! What a setup's probing operations will probe (`domain::probing::preview`), for
//! `ToolpathData::probing`, and what the setup leaves out of its program, for
//! `ToolpathData::ghosts`. Work coordinates, mm.

use std::collections::HashMap;
use std::sync::Arc;

use openspindle_domain::compile::compile::{CompiledSetup, compile_operation};
use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::operations::operation::{Operation, OperationSource};
use openspindle_domain::operations::toolpath_parts::suppressed_parts;
use openspindle_domain::probing::preview::{
    PreviewFrame, get_probe_touches, get_probing_preview, register_probe_grid, register_probe_touch,
};
use openspindle_domain::setup::active::is_suppressed;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::tools::tool::Tool;
use openspindle_nc::gcode::{GCodeSegment, parse_gcode};
use openspindle_ports::{GhostPath, MoveKind, OperationId, ProbePreview, ProbeTouch};

/// A move index as the ports count it.
fn index(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The operation whose lines of the compiled program hold `line`.
fn operation_at(compiled: &CompiledSetup, line: usize) -> Option<OperationId> {
    compiled
        .spans
        .iter()
        .find(|span| (span.start_line..=span.end_line).contains(&line))
        .map(|span| OperationId::new(span.operation_id.clone()))
}

/// The setup's probe grids and touch-offs as its machine definition's firmware reads its compiled program,
/// registered on the bed, lying on the stock's top (else at the work origin's height): one
/// preview a grid, and one an operation for its touches. Move indices are into `segments`, the
/// moves the machine makes for the compiled program (`machine_program`).
pub(crate) fn previews(
    plate: &Setup,
    compiled: &CompiledSetup,
    segments: &[GCodeSegment],
) -> Arc<[ProbePreview]> {
    let kit = definition_for_setup(plate);
    let probing = kit.and_then(|kit| kit.probing.as_ref());
    let program = &compiled.program;
    let setup = &plate.assembly;
    let models = plate.source();
    let Ok(origin) = plate.work_origin() else { return Arc::default() };
    let surface = match plate.stock() {
        Some(_) => match plate.stock_box() {
            Some(stock) => stock.max[2],
            None => return Arc::default(),
        },
        None => origin[2],
    };
    // A point of a frame at the surface, in work coordinates: the bed's is placed, the others are
    // relative to the work origin as NC places them.
    let at = |frame: PreviewFrame, [x, y]: [f64; 2]| match frame {
        PreviewFrame::Bed => [x - origin[0], y - origin[1], surface - origin[2]],
        PreviewFrame::Machine | PreviewFrame::Probe => [x, y, surface - origin[2]],
    };
    let mut out = Vec::new();

    for grid in get_probing_preview(program, probing).grids {
        let Some(grid) = register_probe_grid(&grid, setup, &models) else { continue };
        let Some(operation) = operation_at(compiled, grid.source_line) else { continue };
        // Each sample's first move: the grid's block makes them, tagged with the sample.
        let mut first: HashMap<usize, u32> = HashMap::new();
        for (i, segment) in segments.iter().enumerate() {
            if segment.line == grid.source_line
                && let Some(point) = segment.probe_point
            {
                first.entry(point).or_insert(index(i));
            }
        }
        let count = |value: f64| if value.is_finite() && value > 0.0 { value as u32 } else { 0 };
        out.push(ProbePreview {
            operation,
            grid: grid.samples.iter().map(|&sample| at(grid.frame, sample)).collect(),
            columns: count(grid.points[0]),
            rows: count(grid.points[1]),
            sample_moves: (0..grid.samples.len())
                .map(|k| first.get(&k).copied().unwrap_or(u32::MAX))
                .collect(),
            touches: Vec::new(),
        });
    }

    let mut touches: Vec<ProbePreview> = Vec::new();
    for touch in get_probe_touches(program, probing) {
        let Some(touch) = register_probe_touch(&touch, setup, &models) else { continue };
        let Some(operation) = operation_at(compiled, touch.source_line) else { continue };
        let to = at(touch.frame, touch.at);
        let on_line = |segment: &GCodeSegment| segment.line == touch.source_line;
        let made = segments
            .iter()
            .position(|segment| on_line(segment) && segment.probing)
            .or_else(|| segments.iter().position(on_line));
        let from = made.and_then(|i| segments.get(i)).map_or(to, |segment| segment.start);
        let touch = ProbeTouch { from, to, move_index: made.map_or(u32::MAX, index) };
        match touches.iter_mut().find(|preview| preview.operation == operation) {
            Some(preview) => preview.touches.push(touch),
            None => touches.push(ProbePreview {
                operation,
                grid: Vec::new(),
                columns: 0,
                rows: 0,
                sample_moves: Vec::new(),
                touches: vec![touch],
            }),
        }
    }
    out.extend(touches);
    out.into()
}

/// The moves of `segments` the ghost draws (cutting and probing, never rapids) whose line
/// `keep` says.
fn ghost(
    operation: &Operation,
    segments: &[GCodeSegment],
    keep: impl Fn(usize) -> bool,
) -> Option<GhostPath> {
    let point = |p: [f64; 3]| p.map(|value| value as f32);
    let moves: Vec<&GCodeSegment> =
        segments.iter().filter(|segment| !segment.rapid && keep(segment.line)).collect();
    if moves.is_empty() {
        return None;
    }
    Some(GhostPath {
        operation: OperationId::new(operation.id.clone()),
        from: moves.iter().map(|segment| point(segment.start)).collect(),
        to: moves.iter().map(|segment| point(segment.end)).collect(),
        kind: moves
            .iter()
            .map(|segment| match segment {
                segment if segment.probing => MoveKind::Probe,
                segment if segment.arc => MoveKind::Arc,
                _ => MoveKind::Feed,
            })
            .collect(),
    })
}

/// A PCB operation's whole generated program, its suppressed parts included.
fn whole_program(operation: &Operation) -> Option<Vec<GCodeSegment>> {
    match &operation.source {
        OperationSource::Pcb(source) => {
            source.nc.as_deref().map(|nc| parse_gcode(nc, Some(&operation.name), None).segments)
        }
        _ => None,
    }
}

/// What the setup leaves out of its program, where it would be: each suppressed operation's own
/// program, and the suppressed parts of the others. Compiles
/// each suppressed operation, so it runs in the blocking compute.
pub(crate) fn ghosts(plate: &Setup, tools: &[Tool]) -> Arc<[GhostPath]> {
    let kit = definition_for_setup(plate);
    let mut out = Vec::new();
    for operation in &plate.operations {
        if is_suppressed(operation) {
            let segments = whole_program(operation)
                .unwrap_or_else(|| compile_operation(plate, operation, tools).program.segments);
            out.extend(ghost(operation, &segments, |_| true));
            continue;
        }
        if operation.suppressed_parts.as_ref().is_none_or(Vec::is_empty) {
            continue;
        }
        let Some(parts) = kit.and_then(|kit| suppressed_parts(operation, &kit.tool_numbers)) else {
            continue;
        };
        if parts.matched.is_empty() {
            continue;
        }
        let Some(segments) = whole_program(operation) else { continue };
        let lines: Vec<(usize, usize)> = parts
            .parts
            .iter()
            .filter(|part| parts.matched.contains(&part.index))
            .map(|part| (part.start_line, part.end_line))
            .collect();
        out.extend(ghost(operation, &segments, |line| lines.iter().any(|&(a, b)| (a..=b).contains(&line))));
    }
    out.into()
}
