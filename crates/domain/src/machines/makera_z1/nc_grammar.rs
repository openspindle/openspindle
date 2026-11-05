//! The Z1's own blocks beyond plain three-axis machining, as combining operations reads them: its park, its probes' routines, path control, waiting and its switches.

use std::collections::HashSet;

use openspindle_nc::block::NcWord;

use crate::compile::nc_unit::{NcBlockEffect, NcUnitState};
use crate::machines::makera_z1::definition::{PROBE_3D_TOOL, PROBE_TOOL};
use crate::machines::makera_z1::probe_3d::blocks::ORIGIN_ROUTINE;
use crate::machines::makera_z1::wired_probe::blocks::{
    FIRMWARE_ROUTINE, GRID, PROBE_SETUP_CODES, probe_fields,
};
use crate::operations::operation::ProbingTask;
use crate::primitives::COORDINATE_LIMIT;
use openspindle_nc::numbers::number_text;

/// Path control: G61 exact path, G61.1 exact stop and G64 blending. The Z1 firmware has none (it
/// corners by junction deviation, M205), so these blocks change nothing and no operation boundary
/// has to restore them.
const PATH_CONTROL_CODES: [f64; 3] = [61.0, 61.1, 64.0];

/// M400, which waits until the moves before it are done (Robot.cpp) and changes nothing else.
const WAIT_FOR_MOVES: f64 = 400.0;

/// M400 alone in its block: it waits for the moves before it and changes nothing.
pub fn is_z1_wait(words: &[NcWord]) -> bool {
    matches!(words, [word] if word.letter == 'M' && word.value == WAIT_FOR_MOVES)
}

/// Switches the firmware turns on and off without moving (its switch modules, configZ1.default):
/// the extend-out port (M851, M852), which runs the external extractor, the work light (M821,
/// M822) and the beeper (M861, M862). CAM programs switch them, each after an M400.
const SWITCH_CODES: [f64; 6] = [851.0, 852.0, 821.0, 822.0, 861.0, 862.0];

/// The extend-out port's on code, which may set its PWM duty cycle in percent (S).
const EXTEND_OUT_ON: f64 = 851.0;
const EXTEND_OUT_OFF: f64 = 852.0;

/// Whether a block switches the extend-out port, which runs the external extractor, on (M851) or
/// off (M852), as Makera's CAM does around the spindle's start and stop; None for any other.
pub fn z1_vacuum_switch(words: &[NcWord]) -> Option<bool> {
    for word in words {
        if word.letter == 'M' {
            if word.value == EXTEND_OUT_ON {
                return Some(true);
            }
            if word.value == EXTEND_OUT_OFF {
                return Some(false);
            }
        }
    }
    None
}

/// G28, which parks the Z1 rather than homing it.
const PARK: f64 = 28.0;

const FIELDS: &str = "Probe blocks need explicit, unique supported fields.";

/// Whether the probe an operation's probing runs with is active: the 3D probe finds origins, a
/// single surface is touched with T0 or the 3D probe, T0 does the rest.
fn probe_active(state: &NcUnitState) -> bool {
    match state.policy.probing {
        Some(ProbingTask::Origin) => is_active(state, PROBE_3D_TOOL),
        Some(ProbingTask::SingleSurface) => is_active(state, PROBE_TOOL) || is_active(state, PROBE_3D_TOOL),
        _ => is_active(state, PROBE_TOOL),
    }
}

/// Whether `tool` is the active tool.
fn is_active(state: &NcUnitState, tool: i64) -> bool {
    state.active_tool == Some(tool)
}

/// The 3D probing routines' subcodes as numbers: M480.1 to M480.9, and M480.10, which reads as
/// M480.1. The firmware reads the digits after the point as a whole number.
const ORIGIN_ROUTINES: [f64; 9] = [480.1, 480.2, 480.3, 480.4, 480.5, 480.6, 480.7, 480.8, 480.9];

type Reading = Result<NcBlockEffect, String>;

fn fail(message: impl Into<String>) -> Reading {
    Err(message.into())
}

/// Whether a value is a finite whole number.
fn is_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0
}

/// A park, as Makera's CAM ends its programs: G28 alone in its block, optionally numbered. The
/// firmware lifts Z to its clearance height, then moves X and Y to its clearance position, both
/// in machine coordinates (ATCHandler).
pub fn is_z1_park(words: &[NcWord]) -> bool {
    words.iter().any(|word| word.letter == 'G' && word.value == PARK)
        && words.iter().all(|word| word.letter == 'N' || (word.letter == 'G' && word.value == PARK))
}

/// The Z1's own blocks beyond plain three-axis machining, as combining operations reads them: the
/// park its programs may end with, the wired probe's routines, which only its probing operations
/// may run with T0 active (a single surface's with T9999 too), the 3D probe's, which only 3D
/// probing may run with its tool active,
/// path control, which its firmware ignores, waiting for moves to finish, and its switches. None
/// for any other block (`NcGrammar`).
pub fn read_z1_block(words: &[NcWord], state: &NcUnitState) -> Option<Reading> {
    let g_codes: Vec<NcWord> = words.iter().filter(|word| word.letter == 'G').copied().collect();
    let m_codes: Vec<NcWord> = words.iter().filter(|word| word.letter == 'M').copied().collect();
    let has_g = |matches: &dyn Fn(f64) -> bool| g_codes.iter().any(|word| matches(word.value));
    let has_m = |matches: &dyn Fn(f64) -> bool| m_codes.iter().any(|word| matches(word.value));
    if has_g(&|value| value == PARK) {
        return Some(park(words));
    }
    if has_g(&|value| value == GRID) {
        return Some(probe_grid(words, &g_codes, state));
    }
    if has_g(&|value| value.trunc() == 38.0) {
        return Some(touch_probe(words, &g_codes, state));
    }
    if has_g(&|value| value == 10.0) {
        return Some(work_z(words, &g_codes, state));
    }
    if has_m(&|value| value == FIRMWARE_ROUTINE) {
        return Some(firmware_probe(words, &g_codes, &m_codes, state));
    }
    if has_m(&|value| value.trunc() == ORIGIN_ROUTINE) {
        return Some(origin_routine(words, &g_codes, &m_codes, state));
    }
    if has_m(&|value| PROBE_SETUP_CODES.contains(&value)) {
        return Some(probe_setup(words, &m_codes, state));
    }
    if has_g(&|value| value == 53.0) {
        return Some(probe_travel(words, &g_codes, state));
    }
    if has_g(&|value| PATH_CONTROL_CODES.contains(&value)) {
        return Some(path_control(words, &g_codes));
    }
    if has_m(&|value| value == WAIT_FOR_MOVES) {
        return Some(wait_for_moves(words));
    }
    let switched = m_codes.iter().find(|word| SWITCH_CODES.contains(&word.value))?;
    Some(switch_block(words, &m_codes, switched))
}

/// A switch alone in its block: it moves nothing and changes nothing an operation reads. The
/// extend-out port's M851 may carry a non-negative S, which the firmware caps at 100 percent.
fn switch_block(words: &[NcWord], m_codes: &[NcWord], code: &NcWord) -> Reading {
    let fields: Vec<&NcWord> = words.iter().filter(|word| word.letter != 'N' && word.letter != 'M').collect();
    let duty_cycle = code.value == EXTEND_OUT_ON
        && matches!(fields.as_slice(), [field] if field.letter == 'S' && field.value >= 0.0);
    if m_codes.len() != 1 || (!fields.is_empty() && !duty_cycle) {
        return fail(if code.value == EXTEND_OUT_ON {
            "M851 is supported only alone in its block, with an optional non-negative S.".to_owned()
        } else {
            format!("M{} is supported only alone in its block.", number_text(code.value))
        });
    }
    Ok(NcBlockEffect::default())
}

/// M400 alone in its block: the moves before it finish, and nothing changes.
fn wait_for_moves(words: &[NcWord]) -> Reading {
    if words.iter().filter(|word| word.letter != 'N').count() != 1 {
        return fail("M400 is supported only alone in its block.");
    }
    Ok(NcBlockEffect::default())
}

/// G28 parks only alone in its block, after the program's last move.
fn park(words: &[NcWord]) -> Reading {
    if !is_z1_park(words) {
        return fail("G28 is supported only alone in its block, to park after the program's last move.");
    }
    Ok(NcBlockEffect { park: true, ..NcBlockEffect::default() })
}

/// A rectangular G32 grid, relative to where the probe is (R1).
fn probe_grid(words: &[NcWord], g_codes: &[NcWord], state: &NcUnitState) -> Reading {
    if state.policy.probing != Some(ProbingTask::Grid)
        || !is_active(state, PROBE_TOOL)
        || state.spindle_running
        || !state.metric
        || !state.absolute
    {
        return fail(
            "Rectangular probing requires a height-map operation, active T0, a stopped spindle and G21 G90.",
        );
    }
    if g_codes.len() != 1 || state.grids >= 1 {
        return fail("A height-map operation must contain one explicit rectangular G32 grid.");
    }
    let Some(values) = probe_fields(words, &['N', 'G', 'R', 'X', 'Y', 'A', 'B', 'I', 'J', 'H']) else {
        return fail(FIELDS);
    };
    let value = |letter: char| values.get(&letter).copied();
    let refused = || {
        fail(
            "G32 requires R1, bounded XY, positive AB, integer IJ of at least 2 with at most 10,000 points, and positive optional H.",
        )
    };
    let (Some(x), Some(y), Some(width), Some(depth), Some(columns), Some(rows)) =
        (value('X'), value('Y'), value('A'), value('B'), value('I'), value('J'))
    else {
        return refused();
    };
    let clearance = value('H');
    if value('R') != Some(1.0)
        || ![x, y, width, depth, x + width, y + depth].iter().all(|value| value.abs() <= COORDINATE_LIMIT)
        || width <= 0.0
        || depth <= 0.0
        || !is_integer(columns)
        || !is_integer(rows)
        || columns < 2.0
        || rows < 2.0
        || columns * rows > 10_000.0
        || clearance.is_some_and(|clearance| clearance <= 0.0 || clearance > COORDINATE_LIMIT)
    {
        return refused();
    }
    Ok(NcBlockEffect { grid: true, ..NcBlockEffect::default() })
}

/// A straight Z touch. The firmware reads G38.2 distances as relative; G91 must say so.
fn touch_probe(words: &[NcWord], g_codes: &[NcWord], state: &NcUnitState) -> Reading {
    if state.policy.probing != Some(ProbingTask::SingleSurface)
        || !probe_active(state)
        || state.spindle_running
        || !state.metric
        || state.absolute
    {
        return fail(
            "Touch probing requires a single surface operation, active T0 or T9999, a stopped spindle and G21 G91.",
        );
    }
    let Some(values) = probe_fields(words, &['N', 'G', 'Z', 'F']) else {
        return fail(FIELDS);
    };
    let z = values.get(&'Z').copied();
    let feed = values.get(&'F').copied();
    let downward = z.is_some_and(|z| (-COORDINATE_LIMIT..0.0).contains(&z));
    if !matches!(g_codes, [code] if code.value == 38.2) || !downward || !feed.is_some_and(|feed| feed > 0.0) {
        return fail("Touches must be G38.2 with a downward Z of at most 10,000 mm and a positive F.");
    }
    // Later coordinates must select their motion again rather than continue a probe move.
    Ok(NcBlockEffect { touch: true, motion: Some(None), ..NcBlockEffect::default() })
}

/// The firmware's own probing (ATCHandler M495): the rectangular grid with X Y A B I J H, or the
/// Z probe with X Y O F, which sets work Z at the contact and leaves G91. Without F its Z probe is
/// the fourth-axis one and without H it does not level, so neither is accepted.
fn firmware_probe(words: &[NcWord], g_codes: &[NcWord], m_codes: &[NcWord], state: &NcUnitState) -> Reading {
    let grid = state.policy.probing == Some(ProbingTask::Grid);
    if (!grid && state.policy.probing != Some(ProbingTask::SingleSurface))
        || !probe_active(state)
        || state.spindle_running
        || !state.metric
        || !state.absolute
        || !g_codes.is_empty()
        || m_codes.len() != 1
    {
        return fail(
            "The firmware's probing (M495) requires a height-map operation with active T0, or a single surface operation with active T0 or T9999, a stopped spindle and G21 G90.",
        );
    }
    let allowed: &[char] =
        if grid { &['N', 'M', 'X', 'Y', 'A', 'B', 'I', 'J', 'H'] } else { &['N', 'M', 'X', 'Y', 'O', 'F'] };
    let Some(values) = probe_fields(words, allowed) else {
        return fail(FIELDS);
    };
    let value = |letter: char| values.get(&letter).copied();
    let bounded = |letters: &[char]| {
        letters.iter().all(|letter| value(*letter).is_some_and(|value| value.abs() <= COORDINATE_LIMIT))
    };
    // Later coordinates must select their motion again rather than continue the firmware's.
    if !grid {
        if !bounded(&['X', 'Y', 'O', 'F']) {
            return fail("M495 probes Z at bounded X Y with its O and F offsets.");
        }
        return Ok(NcBlockEffect {
            touch: true,
            absolute: Some(false),
            motion: Some(None),
            ..NcBlockEffect::default()
        });
    }
    let positive = |letter: char| value(letter).is_some_and(|value| value > 0.0);
    let columns = value('I');
    let rows = value('J');
    let counted = match (columns, rows) {
        (Some(columns), Some(rows)) => {
            is_integer(columns)
                && is_integer(rows)
                && columns >= 2.0
                && rows >= 2.0
                && columns * rows <= 10_000.0
        }
        _ => false,
    };
    if state.grids >= 1
        || !bounded(&['X', 'Y', 'A', 'B', 'H'])
        || !positive('A')
        || !positive('B')
        || !positive('H')
        || !counted
    {
        return fail(
            "M495 levels one grid: bounded XY, positive A B H, integer I J of at least 2 with at most 10,000 points.",
        );
    }
    Ok(NcBlockEffect { grid: true, motion: Some(None), ..NcBlockEffect::default() })
}

/// The firmware's 3D probing (ATCHandler's M480): D the ball, X and Y the distances, Z the depth,
/// each once. The firmware sets the work origin itself and restores the distance mode after.
fn origin_routine(words: &[NcWord], g_codes: &[NcWord], m_codes: &[NcWord], state: &NcUnitState) -> Reading {
    let runs_routine = matches!(m_codes, [code] if ORIGIN_ROUTINES.contains(&code.value));
    if state.policy.probing != Some(ProbingTask::Origin)
        || !is_active(state, PROBE_3D_TOOL)
        || state.spindle_running
        || !state.metric
        || !state.absolute
        || !g_codes.is_empty()
        || !runs_routine
    {
        return fail(format!(
            "The firmware's 3D probing (M480.1 to M480.10) requires a 3D probing operation, active T{PROBE_3D_TOOL}, a stopped spindle and G21 G90."
        ));
    }
    let Some(values) = probe_fields(words, &['N', 'M', 'D', 'X', 'Y', 'Z']) else {
        return fail(FIELDS);
    };
    let bounded = |letter: &char| {
        values.get(letter).copied().is_none_or(|value| (0.0..=COORDINATE_LIMIT).contains(&value))
    };
    let ball = values.get(&'D').copied();
    if !ball.is_some_and(|ball| ball > 0.0) || !['D', 'X', 'Y', 'Z'].iter().all(bounded) {
        return fail("M480 needs its ball diameter D and non-negative, bounded X, Y and Z.");
    }
    // Later coordinates must select their motion again rather than continue the firmware's.
    Ok(NcBlockEffect { touch: true, motion: Some(None), ..NcBlockEffect::default() })
}

/// Work Z of the active coordinate system at the touched surface.
fn work_z(words: &[NcWord], g_codes: &[NcWord], state: &NcUnitState) -> Reading {
    if state.policy.probing != Some(ProbingTask::SingleSurface)
        || !probe_active(state)
        || state.touches == 0
        || !state.metric
        || !state.absolute
    {
        return fail(
            "Setting work Z requires a single surface operation that has touched the surface with active T0 or T9999, and G21 G90.",
        );
    }
    let Some(values) = probe_fields(words, &['N', 'G', 'L', 'P', 'Z']) else {
        return fail(FIELDS);
    };
    let value = |letter: char| values.get(&letter).copied();
    if g_codes.len() != 1
        || value('L') != Some(20.0)
        || value('P') != Some(0.0)
        || !value('Z').is_some_and(|z| z.abs() <= COORDINATE_LIMIT)
    {
        return fail("Work Z is set only as G10 L20 P0 with a bounded Z.");
    }
    Ok(NcBlockEffect::default())
}

/// The probe's indicator (M494), and clearing height compensation (M370) before anchored travel.
fn probe_setup(words: &[NcWord], m_codes: &[NcWord], state: &NcUnitState) -> Reading {
    let policy = &state.policy;
    let [code] = m_codes else {
        return fail(
            "Probe setup commands are supported only in probing operations with their probe active.",
        );
    };
    if policy.probing.is_none() || !probe_active(state) {
        return fail(
            "Probe setup commands are supported only in probing operations with their probe active.",
        );
    }
    if probe_fields(words, &['N', 'M']).is_none() {
        return fail(FIELDS);
    }
    if code.value == 370.0 && !policy.anchored_probing {
        return fail("Clearing height compensation is supported only for explicit anchored probe placement.");
    }
    Ok(NcBlockEffect::default())
}

/// The probe's travel in machine coordinates, to a stored anchor or its trace height; an
/// outline's trace also follows edges there, along `G53 G1 X Y F` with a feed of its own.
fn probe_travel(words: &[NcWord], g_codes: &[NcWord], state: &NcUnitState) -> Reading {
    let policy = &state.policy;
    let traced =
        policy.probing == Some(ProbingTask::Outline) && g_codes.get(1).is_some_and(|code| code.value == 1.0);
    let explicit =
        matches!(g_codes, [machine, motion] if machine.value == 53.0 && (motion.value == 0.0 || traced));
    if policy.probing.is_none() || !probe_active(state) || !state.metric || !state.absolute || !explicit {
        return fail(
            "Machine-coordinate probe travel requires the operation's probe active, G21 G90 and an explicit G53 G0 block (G53 G1 only in an outline trace).",
        );
    }
    let bounded = |axes: &[f64]| !axes.is_empty() && axes.iter().all(|value| value.abs() <= COORDINATE_LIMIT);
    if traced {
        let values = probe_fields(words, &['N', 'G', 'X', 'Y', 'F']);
        let feed = values.as_ref().and_then(|values| values.get(&'F').copied());
        let xy: Vec<f64> = ['X', 'Y']
            .iter()
            .filter_map(|axis| values.as_ref().and_then(|values| values.get(axis).copied()))
            .collect();
        if values.is_none() || !feed.is_some_and(|feed| feed > 0.0) || !bounded(&xy) {
            return fail(
                "An outline's machine-coordinate trace needs bounded X and Y and a positive F in each G53 G1 block.",
            );
        }
        return Ok(NcBlockEffect { motion: Some(Some(1)), ..NcBlockEffect::default() });
    }
    let Some(values) = probe_fields(words, &['N', 'G', 'X', 'Y', 'Z']) else {
        return fail(FIELDS);
    };
    let axes: Vec<f64> = ['X', 'Y', 'Z'].iter().filter_map(|axis| values.get(axis).copied()).collect();
    if !bounded(&axes) {
        return fail("Machine-coordinate probe travel needs bounded XYZ coordinates.");
    }
    Ok(NcBlockEffect { motion: Some(Some(0)), ..NcBlockEffect::default() })
}

/// Path control alone in its block: G61, G61.1 or G64 with optional P and Q tolerances.
fn path_control(words: &[NcWord], g_codes: &[NcWord]) -> Reading {
    let fields: Vec<&NcWord> = words.iter().filter(|word| word.letter != 'G').collect();
    let letters: HashSet<char> = fields.iter().map(|word| word.letter).collect();
    let blending = g_codes.first().is_some_and(|code| code.value == 64.0);
    let refused = fields
        .iter()
        .filter(|word| word.letter != 'N')
        .any(|word| !['P', 'Q'].contains(&word.letter) || word.value < 0.0 || !blending);
    if g_codes.len() != 1 || letters.len() < fields.len() || refused {
        return fail(
            "Path control must be G61, G61.1 or G64 with optional non-negative P and Q, alone in its block.",
        );
    }
    Ok(NcBlockEffect::default())
}
