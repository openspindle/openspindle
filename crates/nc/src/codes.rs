//! What the G and M codes and the words of a block mean, as every reader of NC takes them: the
//! interpreter (`modal_state`), the preview, combining, sections and program events. A machine's
//! own codes are its machine definition's.

use crate::block::NcWord;

/// G0 to G3: the motion modes, a rapid, a feed move and the two arcs.
pub const MOTION_CODES: [f64; 4] = [0.0, 1.0, 2.0, 3.0];
/// G17, G18 and G19: the planes arcs turn in.
pub const PLANE_CODES: [f64; 3] = [17.0, 18.0, 19.0];
/// G4: a dwell, whose words are how long it waits rather than a move.
pub const DWELL: f64 = 4.0;
/// G20 and G21: inches and millimetres.
pub const INCHES: f64 = 20.0;
pub const MILLIMETRES: f64 = 21.0;
/// G90 and G91: absolute and relative distances.
pub const ABSOLUTE: f64 = 90.0;
pub const RELATIVE: f64 = 91.0;
/// G90.1 and G91.1: arc centres as positions, or as offsets from the arc's start.
pub const ABSOLUTE_CENTRES: f64 = 90.1;
pub const RELATIVE_CENTRES: f64 = 91.1;
/// G53: a move in machine coordinates.
pub const MACHINE_COORDINATES: f64 = 53.0;
/// G92 sets the work position where the tool is; G92.1 clears it.
pub const SET_POSITION: f64 = 92.0;
pub const CLEAR_POSITION: f64 = 92.1;
/// G80 cancels a canned cycle; G81 to G89 are the cycles.
pub const CANCEL_CYCLE: f64 = 80.0;
pub const CANNED_CYCLES: std::ops::RangeInclusive<f64> = 81.0..=89.0;
/// G54 to G59.3: the work coordinate systems.
pub const WORK_OFFSETS: [f64; 9] = [54.0, 55.0, 56.0, 57.0, 58.0, 59.0, 59.1, 59.2, 59.3];
/// Codes whose moves leave the work coordinates or reset them (G10, G28, G30, G53, G92), with
/// any subcode.
pub const LEAVES_WORK: [f64; 5] = [10.0, 28.0, 30.0, 53.0, 92.0];

/// M0 and M1: a pause, and an optional one.
pub const PAUSE: f64 = 0.0;
pub const OPTIONAL_PAUSE: f64 = 1.0;
/// M2 and M30: the program's end.
pub const PROGRAM_END: [f64; 2] = [2.0, 30.0];
/// M3 and M4 start the spindle, clockwise and counterclockwise; M5 stops it.
pub const SPINDLE_CLOCKWISE: f64 = 3.0;
pub const SPINDLE_COUNTERCLOCKWISE: f64 = 4.0;
pub const SPINDLE_OFF: f64 = 5.0;
/// M6: a change to the tool T selected.
pub const TOOL_CHANGE: f64 = 6.0;
/// M220: a feed override, its S in percent.
pub const FEED_OVERRIDE: f64 = 220.0;
/// M codes an S word may share a block with and still be the spindle speed.
pub const SPEED_M_CODES: [f64; 8] = [3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 30.0];

/// The axes a move goes along.
pub const AXES: [char; 3] = ['X', 'Y', 'Z'];
/// Words that move the machine or place it by an axis: the linear and rotary axes, and an arc's
/// centre and radius.
pub const MOVING_WORDS: [char; 10] = ['X', 'Y', 'Z', 'A', 'B', 'C', 'I', 'J', 'K', 'R'];

/// Whether a word is the code `letter` `code`, as G53 or M6.
pub fn is_code(word: &NcWord, letter: char, code: f64) -> bool {
    word.letter == letter && word.value == code
}

/// Whether a word ends the program: M2 or M30.
pub fn is_program_end(word: &NcWord) -> bool {
    word.letter == 'M' && PROGRAM_END.contains(&word.value)
}

/// Whether a word moves the machine or places it by an axis (`MOVING_WORDS`).
pub fn is_moving(word: &NcWord) -> bool {
    MOVING_WORDS.contains(&word.letter)
}

/// Whether a G code is a motion mode (`MOTION_CODES`).
pub fn is_motion(code: f64) -> bool {
    MOTION_CODES.contains(&code)
}
