//! The G-code interpreter every reader of NC follows: what a program has set before each of its
//! lines, by the one code table (`codes`). The preview, combining, sections, splitting, program
//! events and the program rules step through it.

use crate::block::{NcBlock, NcWord};

use super::codes::{
    ABSOLUTE, ABSOLUTE_CENTRES, AXES, CANCEL_CYCLE, CANNED_CYCLES, DWELL, INCHES, LEAVES_WORK, MILLIMETRES,
    PLANE_CODES, PROGRAM_END, RELATIVE, RELATIVE_CENTRES, SPEED_M_CODES, SPINDLE_CLOCKWISE,
    SPINDLE_COUNTERCLOCKWISE, SPINDLE_OFF, TOOL_CHANGE, WORK_OFFSETS, is_motion,
};

/// What a program has set and where its tool is before one of its lines: the modes a line
/// split off into an operation of its own must set again, and the position arcs start from.
/// None for what the program has not set; a position axis is NaN until a move places it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModalState {
    /// G20 or G21.
    pub units: Option<u8>,
    /// G90 or G91.
    pub distance: Option<u8>,
    /// G17, G18 or G19.
    pub plane: Option<u8>,
    pub work_offset: Option<f64>,
    /// G0 to G3; None before any, and after a canned cycle or its cancel (G80 to G89).
    pub motion: Option<u8>,
    pub feed: Option<f64>,
    pub selected_tool: Option<f64>,
    pub active_tool: Option<f64>,
    pub spindle_speed: Option<f64>,
    pub spindle_on: bool,
    /// Arc centres given as positions (G90.1) rather than offsets from the arc's start.
    pub absolute_centres: bool,
    /// In the program's units and work coordinates.
    pub position: [f64; 3],
}

pub fn initial_modal_state() -> ModalState {
    ModalState {
        units: None,
        distance: None,
        plane: None,
        work_offset: None,
        motion: None,
        feed: None,
        selected_tool: None,
        active_tool: None,
        spindle_speed: None,
        spindle_on: false,
        absolute_centres: false,
        position: [f64::NAN; 3],
    }
}

impl Default for ModalState {
    fn default() -> Self {
        initial_modal_state()
    }
}

fn value_of(words: &[NcWord], letter: char) -> Option<f64> {
    words.iter().find(|word| word.letter == letter).map(|word| word.value)
}

/// The state after a block: its modes, tool, spindle and feed, and where its move ends.
pub fn next_modal_state(state: &ModalState, block: &NcBlock) -> ModalState {
    if block.problem.is_some() || block.words.is_empty() || block.message.is_some() {
        return *state;
    }
    let mut next = *state;
    let words = &block.words;
    let codes = |letter: char| words.iter().filter(move |word| word.letter == letter).map(|word| word.value);
    for g in codes('G') {
        if is_motion(g) {
            next.motion = Some(g as u8);
        } else if g == CANCEL_CYCLE || CANNED_CYCLES.contains(&g) {
            next.motion = None;
        } else if PLANE_CODES.contains(&g) {
            next.plane = Some(g as u8);
        } else if g == INCHES && next.units != Some(20) {
            next.position = next.position.map(|axis| axis / 25.4);
            next.units = Some(20);
        } else if g == MILLIMETRES && next.units == Some(20) {
            next.position = next.position.map(|axis| axis * 25.4);
            next.units = Some(21);
        } else if g == MILLIMETRES {
            next.units = Some(21);
        } else if g == ABSOLUTE || g == RELATIVE {
            next.distance = Some(g as u8);
        } else if g == ABSOLUTE_CENTRES {
            next.absolute_centres = true;
        } else if g == RELATIVE_CENTRES {
            next.absolute_centres = false;
        } else if WORK_OFFSETS.contains(&g) {
            next.work_offset = Some(g);
            // Another coordinate system places the tool elsewhere in it.
            if Some(g) != state.work_offset {
                next.position = [f64::NAN; 3];
            }
        }
    }
    if let Some(tool) = value_of(words, 'T') {
        next.selected_tool = Some(tool);
    }
    if let Some(feed) = value_of(words, 'F') {
        next.feed = Some(feed);
    }
    let dwells = codes('G').any(|g| g == DWELL);
    // A dwell's S is how long it waits, as the firmware that reads S there takes it.
    if let Some(speed) = value_of(words, 'S')
        && !dwells
        && codes('M').all(|m| SPEED_M_CODES.contains(&m))
    {
        next.spindle_speed = Some(speed);
    }
    for m in codes('M') {
        if m == SPINDLE_CLOCKWISE || m == SPINDLE_COUNTERCLOCKWISE {
            next.spindle_on = true;
        } else if m == SPINDLE_OFF || PROGRAM_END.contains(&m) {
            next.spindle_on = false;
        } else if m == TOOL_CHANGE {
            next.active_tool = next.selected_tool;
        }
    }
    // Moves that leave the work coordinates, or reset them, leave the position unknown.
    let leaves = codes('G').any(|g| LEAVES_WORK.contains(&g.trunc()));
    let moves = !dwells && AXES.iter().any(|axis| value_of(words, *axis).is_some());
    for (index, axis) in AXES.iter().enumerate() {
        let Some(value) = value_of(words, *axis) else { continue };
        if leaves {
            next.position[index] = f64::NAN;
        } else if moves {
            next.position[index] =
                if next.distance == Some(91) { next.position[index] + value } else { value };
        }
    }
    next
}

/// The state before each of a program's blocks, and after its last: `states[index]` is before
/// `blocks[index]`.
pub fn modal_states(blocks: &[NcBlock]) -> Vec<ModalState> {
    let mut states = Vec::with_capacity(blocks.len() + 1);
    let mut state = initial_modal_state();
    states.push(state);
    for block in blocks {
        state = next_modal_state(&state, block);
        states.push(state);
    }
    states
}
