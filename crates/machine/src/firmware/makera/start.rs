//! Starting a prepared program from one of its lines. The machine plays a file of the lines from
//! there on, led by what those lines expect: the tool, the modes, the spindle and the tool over the
//! place the line before ended. The firmware's own `goto` is not used: it needs a file already
//! suspended at an `M600`, and a start pause is where the Z1 has lost and repeated played lines.
//! Work offsets are the machine's: nothing written here sets one.

use openspindle_machine_contract::job::{PreparedProgram, ProgramInfo, ProgramStart, part_text};
use openspindle_nc::block::{NcBlock, first_tool_change, read_nc_block};
use openspindle_nc::codes::{AXES, WORK_OFFSETS};
use openspindle_nc::modal_state::{ModalState, initial_modal_state, next_modal_state};
use openspindle_nc::numbers::{decimal_4, grouped, number_text};

use super::parts::{before_line, makera_parts_from, motion, restore_modes};
use crate::firmware::adapter::ProgramError;

/// The Z1's clearance in machine Z, which `coordinate.clearance_z` sets and compiled programs rise
/// to. In millimetres, so the rise is written under G21.
const CLEARANCE: &str = "G53 G0 Z-3";
/// G codes that only set a mode: units, plane, compensation off, cycle off, distance, feed mode.
const MODES: [f64; 13] = [17.0, 18.0, 19.0, 20.0, 21.0, 40.0, 49.0, 80.0, 90.0, 91.0, 90.1, 91.1, 94.0];

fn refused(message: String, line: u64) -> ProgramError {
    ProgramError::new(message, Some(line))
}

/// Whether a line moves along its axes in the mode the lines before it set.
fn moves_in_mode(block: &NcBlock) -> bool {
    let axes = block.words.iter().any(|word| AXES.contains(&word.letter));
    axes && !block.words.iter().any(|word| word.letter == 'G')
}

/// Whether a line leaves the work, the tool and the spindle as they are, or only stops the spindle
/// or rises in machine coordinates, as a program does on its way to a tool change.
fn clears_the_way(block: &NcBlock) -> bool {
    block.has('G', 53.0)
        || block.words.iter().all(|word| match word.letter {
            'G' => MODES.contains(&word.value) || WORK_OFFSETS.contains(&word.value),
            'M' => matches!(word.value, 5.0 | 9.0 | 600.0),
            'T' | 'F' | 'S' => true,
            _ => false,
        })
}

/// Whether the lines reach a tool change before they touch the work: the program then stops the
/// spindle and changes the tool itself, so nothing of the tool before it needs restoring.
fn reaches_tool_change(lines: &[&str]) -> bool {
    for line in lines {
        let block = read_nc_block(line);
        if block.has('M', 6.0) && block.word('T').is_some() {
            return true;
        }
        if !clears_the_way(&block) {
            return false;
        }
    }
    false
}

/// The last line before the start holding one of `codes`, as a block.
fn last_of(lines: &[&str], codes: &[f64]) -> Option<NcBlock> {
    lines
        .iter()
        .rev()
        .map(|line| read_nc_block(line))
        .find(|block| codes.iter().any(|code| block.has('M', *code)))
}

/// The code a machine state was left in, with its S word: the extend-out port's M851 or the feed
/// scale's M220. None while the program left it as the machine has it.
fn machine_state(lines: &[&str], on: f64, off: Option<f64>) -> Option<String> {
    let codes: Vec<f64> = std::iter::once(on).chain(off).collect();
    let block = last_of(lines, &codes)?;
    if !block.has('M', on) {
        return None;
    }
    let code = number_text(on);
    Some(match block.word('S') {
        Some(word) => format!("M{code} S{}", number_text(word.value)),
        None => format!("M{code}"),
    })
}

/// What a line refuses to start from, as the user can correct it.
fn check(modal: &ModalState, lines: &[&str], line: u64, block: &NcBlock) -> Result<(), ProgramError> {
    let name = grouped(line);
    if modal.distance == Some(91) {
        return Err(refused(
            format!("Line {name} runs in incremental mode (G91): choose a line in G90."),
            line,
        ));
    }
    if moves_in_mode(block) && matches!(modal.motion, Some(2 | 3)) {
        return Err(refused(format!("Line {name} continues an arc: choose the line that begins it."), line));
    }
    if moves_in_mode(block) && modal.motion.is_none() {
        return Err(refused(
            format!("Line {name} continues a canned cycle: choose the line that begins it."),
            line,
        ));
    }
    if last_of(lines, &[321.0, 322.0]).is_some_and(|block| block.has('M', 321.0)) {
        return Err(refused(format!("Line {name} runs in laser mode, which cannot be restored."), line));
    }
    Ok(())
}

/// The lines that lead a file starting at `line`: the rise to the clearance, the tool, the modes
/// and rates, the machine's outputs, the spindle, then the move over the place the line before
/// ended and down to it at the program's feed. A straight move with every axis, so a line the
/// player loses or repeats after the spindle's start delay does not change where it ends.
fn lead_in(lines: &[&str], line: u64, modal: &ModalState) -> Vec<String> {
    let index = line as usize - 1;
    let before = &lines[..index];
    let remaining = &lines[index..];
    // Starting inside the shutdown (after the retract) needs no lead-in. Restoring
    // the prior cut here could start a spindle just to stop it again.
    if remaining.iter().all(|code| {
        read_nc_block(code)
            .words
            .iter()
            .all(|word| word.letter == 'M' && matches!(word.value, 2.0 | 5.0 | 9.0 | 30.0))
    }) {
        return Vec::new();
    }
    let state = before_line(lines, line);
    // The compiler starts each operation (and the footer) with a complete retract and
    // shutdown. The new operation may pause or probe before selecting a tool. Never
    // reconstruct the previous cut just to play this boundary.
    let mut commands = remaining.iter().copied().filter(|line| !line.is_empty()).peekable();
    commands.next_if_eq(&"G21 G90 G17 G94");
    let boundary = commands.next() == Some(CLEARANCE) && commands.next() == Some("M5 M9");
    if boundary || reaches_tool_change(remaining) {
        let mut lead = restore_modes(&state);
        lead.extend(motion(&state));
        return lead;
    }
    let mut lead = vec!["G21".to_owned(), CLEARANCE.to_owned()];
    if let Some(tool) = modal.active_tool {
        lead.push(format!("M6 T{}", number_text(tool)));
    }
    lead.extend(restore_modes(&state));
    lead.extend(machine_state(before, 851.0, Some(852.0)));
    lead.extend(machine_state(before, 220.0, None));
    if modal.spindle_on {
        lead.push(match modal.spindle_speed {
            Some(speed) => format!("M3 S{}", number_text(speed)),
            None => "M3".to_owned(),
        });
    }
    let [x, y, z] = modal.position;
    if x.is_finite() && y.is_finite() {
        let (x, y) = (decimal_4(x), decimal_4(y));
        lead.push(format!("G0 X{x} Y{y}"));
        if z.is_finite() {
            lead.push(format!("G1 X{x} Y{y} Z{}", decimal_4(z)));
        }
    }
    lead.extend(motion(&state));
    lead
}

/// The program as the machine plays it from `line`: the same text and line numbers, with its
/// files beginning there, the first led by what the lines before would have set.
pub fn start_makera_program(program: &PreparedProgram, line: u64) -> Result<PreparedProgram, ProgramError> {
    let lines: Vec<&str> = program.text.lines().collect();
    if line < 2 || line > lines.len() as u64 {
        let message = format!("The program's lines run from 1 to {}.", grouped(lines.len() as u64));
        return Err(ProgramError::new(message, None));
    }
    let index = line as usize - 1;
    let mut modal = initial_modal_state();
    for code in &lines[..index] {
        let block = read_nc_block(code);
        modal = next_modal_state(&modal, &block);
        // The Z1 stops for M6 and can travel to its setter. No coordinate of the old
        // tool describes where the new one is, even when the next move sets only Z.
        if block.has('M', 6.0) {
            modal.spindle_on = false;
            modal.position = [f64::NAN; 3];
        }
    }
    let first = lines[index..]
        .iter()
        .find(|code| !code.is_empty())
        .ok_or_else(|| refused("No executable lines remain at this start line.".to_owned(), line))?;
    let block = read_nc_block(first);
    check(&modal, &lines[..index], line, &block)?;
    let lead = lead_in(&lines, line, &modal);
    let parts = makera_parts_from(&lines, line, lead)?;
    let tool = parts.first().and_then(|part| first_tool_change(&part_text(&lines, part)));
    let start = ProgramStart { line, tool: tool.map(|tool| tool as i32) };
    Ok(PreparedProgram {
        text: program.text.clone(),
        info: ProgramInfo { parts, start: Some(start), ..program.info.clone() },
    })
}
