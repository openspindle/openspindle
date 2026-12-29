//! The grids the Z1's NC probes, as its firmware reads them: planned XY
//! samples for previews.

use std::collections::HashMap;

use crate::geometry::frame::{Vec2, XY, plus};
use crate::primitives::COORDINATE_LIMIT;
use crate::probing::preview::{PROBE_START, PreviewFrame, ProbeAt, ProbeGrid};
use openspindle_nc::gcode::GCodeProgram;

use super::blocks::{FIRMWARE_ROUTINE, GRID, probe_fields};
use super::scan::{is_machine_travel, scan_blocks, travel_target};

/// The samples of a grid from its first one, `size` from it (negative runs back along an axis)
/// with `points` along each axis, in the firmware's visiting order: Makera Z1
/// CartGridStrategy.cpp:674–698 includes both grid edges and visits alternate rows in reverse
/// order.
pub fn grid_samples(start: XY, [width, depth]: Vec2, [columns, rows]: Vec2) -> Vec<XY> {
    let mut samples = Vec::new();
    let mut row = 0.0;
    while row < rows {
        let mut step = 0.0;
        while step < columns {
            let column = if row % 2.0 != 0.0 { columns - step - 1.0 } else { step };
            samples.push(plus(start, [(width * column) / (columns - 1.0), (depth * row) / (rows - 1.0)]));
            step += 1.0;
        }
        row += 1.0;
    }
    samples
}

/// Previews show at most this many planned samples in all.
const MAX_POINTS: usize = 10000;

/// Whether a number is a whole one, as `Number.isInteger` has it.
fn is_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0
}

/// A grid as its block writes it, `offset` from where the probe starts and in that frame; None
/// for one the firmware refuses, one beyond the machine's coordinates, and one of more samples
/// than `room`.
fn grid_from(
    from: &ProbeAt,
    offset: Vec2,
    values: &HashMap<char, f64>,
    source_line: usize,
    room: usize,
) -> Option<ProbeGrid> {
    let value = |letter: char| values.get(&letter).copied().unwrap_or(f64::NAN);
    let [width, depth, columns, rows] = ['A', 'B', 'I', 'J'].map(value);
    let start = plus(from.at, offset);
    let within = [start[0], start[1], width, depth]
        .iter()
        .all(|value| value.is_finite() && value.abs() <= COORDINATE_LIMIT);
    if !within
        || width == 0.0
        || depth == 0.0
        || !is_integer(columns)
        || !is_integer(rows)
        || columns < 2.0
        || rows < 2.0
        || columns * rows > room as f64
    {
        return None;
    }
    let size: Vec2 = [width, depth];
    let points: Vec2 = [columns, rows];
    Some(ProbeGrid {
        source_line,
        frame: from.frame,
        start,
        size,
        points,
        samples: grid_samples(start, size, points),
        clearance: values.get(&'H').copied(),
    })
}

/// Planned XY samples only, never measured heights or inferred Z strokes.
/// Makera Z1 CartGridStrategy.cpp:586–630 uses explicit R1/XYAB/IJ values in mm;
/// `grid_samples` follows its sample order.
/// X/Y offset the current probe start. Only an immediately preceding explicit
/// G53 XY move establishes that start in machine coordinates. Initial contact
/// cycles and unknown machine Z travel are not fabricated as grid samples.
/// The firmware's own auto-leveling (M495 with A/B/I/J) probes the same grid from its
/// X Y; only right after such a G53 travel is that on the bed.
pub fn g32_grids(program: &GCodeProgram) -> Vec<ProbeGrid> {
    let mut grids: Vec<ProbeGrid> = Vec::new();
    let mut point_count = 0;
    let mut scale: Option<f64> = None;
    let mut machine_start: Option<XY> = None;
    for block in scan_blocks(program) {
        let positioned_start = machine_start.take();
        let Some(block) = block else { continue };
        // Of G20 and G21 in one block, the later one sets the units.
        for code in &block.g_codes {
            if *code == 20.0 {
                scale = Some(25.4);
            }
            if *code == 21.0 {
                scale = Some(1.0);
            }
        }
        // Only a complete, immediately preceding G53 XY move establishes a known
        // physical start. Do not infer positions through macros, pauses or work moves.
        if is_machine_travel(&block) {
            let target = travel_target(&block, scale);
            if target.is_some() && block.words.iter().filter(|word| word.letter == 'Z').count() <= 1 {
                machine_start = target;
            }
            continue;
        }
        // The firmware's own auto-leveling starts at its X Y in work coordinates, known on the
        // bed only where a G53 travel has just put the probe there.
        let automation = block.g_codes.is_empty() && block.m_codes == [FIRMWARE_ROUTINE];
        if automation && positioned_start.is_none() {
            continue;
        }
        if !automation && (block.g_codes != [GRID] || !block.m_codes.is_empty()) {
            continue;
        }
        let allowed: &[char] = if automation {
            &['N', 'M', 'X', 'Y', 'A', 'B', 'I', 'J', 'H']
        } else {
            &['N', 'G', 'R', 'X', 'Y', 'A', 'B', 'I', 'J', 'H']
        };
        let Some(values) = probe_fields(&block.words, allowed) else { continue };
        if (!automation && values.get(&'R') != Some(&1.0))
            || !['X', 'Y', 'A', 'B', 'I', 'J'].iter().all(|letter| values.contains_key(letter))
        {
            continue;
        }
        let from = match positioned_start {
            Some(at) => ProbeAt { frame: PreviewFrame::Machine, at },
            None => PROBE_START,
        };
        // M495's X Y is where the travel already is; G32's is an offset from there.
        let offset = if automation {
            [0.0, 0.0]
        } else {
            [values.get(&'X').copied().unwrap_or(f64::NAN), values.get(&'Y').copied().unwrap_or(f64::NAN)]
        };
        let Some(grid) =
            grid_from(&from, offset, &values, block.line, MAX_POINTS.saturating_sub(point_count))
        else {
            continue;
        };
        point_count += grid.samples.len();
        grids.push(grid);
    }
    grids
}
