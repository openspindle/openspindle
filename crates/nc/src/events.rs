//! A program's steps and events: the lines that run, up to its end, and where on them the
//! spindle starts and stops and the program ends, by the code table.

use crate::block::read_nc_block;

use super::codes::{SPINDLE_CLOCKWISE, SPINDLE_COUNTERCLOCKWISE, SPINDLE_OFF, is_program_end};
use super::gcode::source_lines;

/// What a program does at one of its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramEventKind {
    /// M3, or M4 counterclockwise.
    SpindleOn { counterclockwise: bool },
    /// M5.
    SpindleOff,
    /// M2 or M30.
    ProgramEnd,
}

/// An event and its one-based line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramEvent {
    pub line: usize,
    pub kind: ProgramEventKind,
}

/// A program's steps: the one-based lines that run, up to and with its end, and its events on
/// them, in line order and, on one line, in the order of their words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramSteps {
    pub lines: Vec<usize>,
    pub events: Vec<ProgramEvent>,
}

/// The steps and events of a program. A line runs when it can run as written and holds a word
/// other than a line or program number (N, O); a message (M117) runs and has no events.
pub fn program_steps(text: &str) -> ProgramSteps {
    let mut steps = ProgramSteps::default();
    for (index, line) in source_lines(text).iter().enumerate() {
        let block = read_nc_block(line);
        if block.problem.is_some() || !block.words.iter().any(|word| word.letter != 'N' && word.letter != 'O')
        {
            continue;
        }
        let line = index + 1;
        steps.lines.push(line);
        if block.message.is_some() {
            continue;
        }
        let mut ends = false;
        for word in block.words.iter().filter(|word| word.letter == 'M') {
            let kind = if word.value == SPINDLE_CLOCKWISE {
                ProgramEventKind::SpindleOn { counterclockwise: false }
            } else if word.value == SPINDLE_COUNTERCLOCKWISE {
                ProgramEventKind::SpindleOn { counterclockwise: true }
            } else if word.value == SPINDLE_OFF {
                ProgramEventKind::SpindleOff
            } else if is_program_end(word) {
                ends = true;
                ProgramEventKind::ProgramEnd
            } else {
                continue;
            };
            steps.events.push(ProgramEvent { line, kind });
        }
        if ends {
            break;
        }
    }
    steps
}
