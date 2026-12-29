//! Where the Z1's NC touches off, as its firmware reads it: planned XY
//! for previews.

use std::collections::HashMap;

use crate::probing::preview::{PROBE_START, PreviewFrame, ProbeAt, ProbeGrid, ProbeTouch};
use openspindle_nc::gcode::GCodeProgram;

use super::blocks::{FIRMWARE_ROUTINE, GRID, TOUCH_CODES};
use super::scan::{scan_blocks, travel_target};

/// Where a grid leaves the probe: above its last sample, in its frame; None without one.
fn grid_end(grid: &ProbeGrid) -> Option<ProbeAt> {
    grid.samples.last().map(|at| ProbeAt { frame: grid.frame, at: *at })
}

/// Where a program's touch-offs touch, following the probe's XY: its start until the NC moves
/// it (as grids from there are drawn), a complete G53 travel's machine XY, or a grid's last
/// sample, which the firmware leaves the probe above. Tool changes return to it
/// (ATCHandler::on_main_loop); any other XY move loses it. The firmware's Z probe (M495 with O)
/// goes to its X Y in work coordinates, known on the bed only right after a G53 travel there.
/// A fast touch and the slow one after it are one touch-off.
pub fn touch_points(program: &GCodeProgram, grids: &[ProbeGrid]) -> Vec<ProbeTouch> {
    let mut ends: HashMap<usize, ProbeAt> = HashMap::new();
    for grid in grids {
        if let Some(end) = grid_end(grid) {
            ends.insert(grid.source_line, end);
        }
    }
    let mut touches: Vec<ProbeTouch> = Vec::new();
    let touch_at =
        |line: usize, probe: &ProbeAt| ProbeTouch { source_line: line, frame: probe.frame, at: probe.at };
    // Where the probe is, or None once the NC has moved it where a preview cannot follow.
    let mut probe: Option<ProbeAt> = Some(PROBE_START);
    let mut touched = false;
    let mut travelled = false;
    let mut scale: Option<f64> = None;
    for block in scan_blocks(program) {
        let after_travel = travelled;
        travelled = false;
        let Some(block) = block else {
            probe = None;
            continue;
        };
        let line = block.line;
        let has = |letter: char| block.words.iter().any(|word| word.letter == letter);
        let has_g = |codes: &[f64]| block.g_codes.iter().any(|code| codes.contains(code));
        // Of G20 and G21 in one block, G21 sets the units.
        if block.g_codes.contains(&20.0) {
            scale = Some(25.4);
        }
        if block.g_codes.contains(&21.0) {
            scale = Some(1.0);
        }
        if let Some(end) = ends.get(&line) {
            probe = Some(*end);
            touched = false;
            continue;
        }
        if block.g_codes.contains(&53.0) {
            if !has('X') && !has('Y') {
                continue;
            }
            probe = travel_target(&block, scale).map(|at| ProbeAt { frame: PreviewFrame::Machine, at });
            travelled = probe.is_some();
            touched = false;
            continue;
        }
        if block.m_codes.contains(&FIRMWARE_ROUTINE) {
            if !(has('O') && after_travel) {
                probe = None;
            }
            if let Some(at) = &probe {
                touches.push(touch_at(line, at));
            }
            touched = probe.is_some();
            continue;
        }
        if has_g(&TOUCH_CODES) {
            // A touch that moves in X or Y probes a side, not the height.
            if has('X') || has('Y') {
                probe = None;
            } else if let Some(at) = probe.as_ref().filter(|_| !touched) {
                touches.push(touch_at(line, at));
                touched = true;
            }
            continue;
        }
        // Offsets and dwells never move; homing, grids and any X or Y do.
        if has_g(&[4.0, 10.0, 92.0]) {
            continue;
        }
        if has('X') || has('Y') || has_g(&[2.0, 3.0, 28.0, 30.0, GRID]) {
            probe = None;
            touched = false;
        }
    }
    touches
}
