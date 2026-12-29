//! The Z1's NC dialect: a program normalized into exactly what its player executes,
//! or why it cannot run.

use openspindle_machine_contract::job::{
    ChangeReason, PreparedProgram, ProgramChange, ProgramInfo, RUN_PROGRAM_BYTES, RUN_PROGRAM_LINES,
};
use openspindle_nc::block::{NcBlock, NcBlockProblem, NcWord, first_tool_change, read_nc_block};
use openspindle_nc::numbers::{grouped, number_text};

use super::parts::makera_parts;
use crate::firmware::adapter::ProgramError;

/// The firmware's executable line buffer (Player gcode queue entries are 64 bytes).
const MAX_EXECUTABLE_LINE: usize = 63;
const MAX_REPORTED_CHANGES: usize = 500;
const MIB: usize = 1024 * 1024;
/// The Z1 has no M0/M1 handler; M600 suspends playback until `resume`.
pub const PROGRAM_PAUSE: &str = "M600";

fn too_large() -> ProgramError {
    ProgramError::new(format!("Run supports NC programs up to {} MiB.", RUN_PROGRAM_BYTES / MIB), None)
}

/// JavaScript's `\s` within ASCII.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// The length of the leading line number, `^N\d+\s*` (any case); 0 without one.
fn line_number_length(code: &str) -> usize {
    let bytes = code.as_bytes();
    if !matches!(bytes.first(), Some(b'N' | b'n')) {
        return 0;
    }
    let rest = bytes.get(1..).unwrap_or_default();
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 {
        return 0;
    }
    let spaces = rest.get(digits..).unwrap_or_default().iter().take_while(|byte| is_space(**byte)).count();
    1 + digits + spaces
}

/// The length of a leading program stop, `^M0*[01](?![\d.])`; None without one.
fn program_stop(code: &str) -> Option<usize> {
    let rest = code.strip_prefix('M')?.as_bytes();
    let zeros = rest.iter().take_while(|byte| **byte == b'0').count();
    let free = |at: usize| !rest.get(at).is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.');
    if rest.get(zeros) == Some(&b'1') && free(zeros + 1) {
        Some(zeros + 2)
    } else if zeros > 0 && free(zeros) {
        Some(zeros + 1)
    } else {
        None
    }
}

/// A program stop alone on its line, `^M0*[01]$`.
fn bare_stop(code: &str) -> bool {
    code.strip_prefix('M')
        .and_then(|rest| rest.strip_suffix(['0', '1']))
        .is_some_and(|zeros| zeros.bytes().all(|byte| byte == b'0'))
}

/// The dialect's program pause, `^M0*600(?![\d.])`.
fn is_pause(code: &str) -> bool {
    code.strip_prefix('M').and_then(|rest| rest.trim_start_matches('0').strip_prefix("600")).is_some_and(
        |rest| !rest.starts_with(|character: char| character.is_ascii_digit() || character == '.'),
    )
}

/// Whether a line starts as a plain NC block, `^[GMTSXYZAFO][\s+\-\d.]`.
fn starts_plain(code: &str) -> bool {
    let bytes = code.as_bytes();
    matches!(bytes.first(), Some(b'G' | b'M' | b'T' | b'S' | b'X' | b'Y' | b'Z' | b'A' | b'F' | b'O'))
        && bytes.get(1).is_some_and(|byte| {
            is_space(*byte) || byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')
        })
}

fn starts_spindle(word: &NcWord) -> bool {
    word.letter == 'M' && (word.value == 3.0 || word.value == 4.0)
}

/// M codes an S word may share a line with and still be the spindle speed, as the preview reads
/// it (`parseGCode`); beside any other M code the S is that code's own, such as M223's override.
const SPEED_M_CODES: [f64; 8] = [3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 30.0];

/// Codes that take a line's S as their own: another M code, or G4, whose S the Z1 dwells for in
/// seconds.
fn owns_s(word: &NcWord) -> bool {
    (word.letter == 'M' && !SPEED_M_CODES.contains(&word.value)) || (word.letter == 'G' && word.value == 4.0)
}

/// Whether a line's S word sets the spindle speed, as on a line of its own, a move or an M3.
fn sets_spindle_speed(block: &NcBlock) -> bool {
    block.words.iter().any(|word| word.letter == 'S') && !block.words.iter().any(owns_s)
}

/// Where the command at the start of `rest` ends, as the dispatcher splits a line; None with it.
fn command_end(rest: &[u8]) -> Option<usize> {
    // As the dispatcher looks, from the command's third character.
    let next = |letters: &[u8], from: usize| {
        rest.get(from..)?.iter().position(|byte| letters.contains(byte)).map(|index| from + index)
    };
    match rest.first() {
        Some(b'M') => next(b"GM", 2),
        Some(b'T' | b'S') => match next(b"M", 2) {
            None => next(b"GST", 2),
            Some(m) => next(b"GMST", m + 2),
        },
        _ => next(if next(b"S", 2).is_some() && next(b"M", 2).is_some() { b"GMST" } else { b"GMT" }, 2),
    }
}

/// The G0 to G3 a word moves in, as the firmware reads a G's whole part; None for another word.
fn motion_code(word: &NcWord) -> Option<u8> {
    let code = word.value.trunc();
    (word.letter == 'G' && (0.0..4.0).contains(&code)).then_some(code as u8)
}

/// The motion mode the firmware's dispatcher keeps (`modal_group_1`, GcodeDispatch.cpp) after a
/// line or one of its commands of `words`, from `modal` before it: a line starting with F runs as
/// G1, each G0 to G3 sets it (a G53 moves in it and leaves it), and M2 sets G1, as M30 does in
/// grbl mode, which the Z1 runs in.
pub(super) fn motion_after(words: &[NcWord], modal: u8) -> u8 {
    let starts_with_feed =
        words.iter().find(|word| word.letter != 'N').is_some_and(|word| word.letter == 'F');
    let mut motion = if starts_with_feed { 1 } else { modal };
    for word in words {
        if let Some(code) = motion_code(word) {
            motion = code;
        } else if word.letter == 'M' && (word.value == 2.0 || word.value == 30.0) {
            motion = 1;
        }
    }
    motion
}

/// The G0 to G3 one of the commands a line runs as (`firmware_commands`) moves in, with the motion
/// mode `modal` before it: its own G, or the mode for a G53 alone; None for a command that does not
/// move. Robot.cpp reads a command's F only when it moves: G0's sets the seek rate, the others'
/// the feed.
pub(super) fn command_motion(words: &[NcWord], modal: u8) -> Option<u8> {
    let first = words.first().filter(|word| word.letter == 'G')?;
    if first.value == 53.0 {
        return Some(modal);
    }
    motion_code(first)
}

/// The commands the firmware's dispatcher runs a line as, one after another (GcodeDispatch.cpp),
/// none for a line it ignores, with the motion mode `modal` before it (`motion_after`). A line
/// starting with a coordinate gets the mode's G in front, one starting with F a G1, and one
/// starting with G then has its first G90, or else G91, moved to the front. A command starting
/// with M ends at the next G or M; with T or S, at the next G, S or T, or when an M follows, at
/// the next G, M, S or T after that M; with G, at the next G, M or T, and at S too when an S and
/// an M follow.
pub(super) fn firmware_commands(code: &str, modal: u8) -> Vec<String> {
    let mut line = match code.as_bytes().first() {
        Some(b'F') => format!("G1 {code}"),
        Some(b'X' | b'Y' | b'Z' | b'A') => format!("G{modal} {code}"),
        _ => code.to_owned(),
    };
    if line.starts_with('G')
        && let Some(mode) = ["G90", "G91"].into_iter().find(|word| line.contains(word))
    {
        line = format!("{mode}{}", line.replacen(mode, "", 1));
    }
    if !line.starts_with(['G', 'M', 'S', 'T']) {
        return vec![];
    }
    let mut commands = vec![];
    let mut rest = line.as_str();
    while !rest.is_empty() {
        let cut = command_end(rest.as_bytes()).unwrap_or(rest.len());
        let Some((command, after)) = rest.split_at_checked(cut) else { break };
        commands.push(command.to_owned());
        rest = after;
    }
    commands
}

/// Whether the command the firmware runs a line's M3 or M4 in has an S word (or it runs none).
/// SpindleControl.cpp sets the speed only from an S of the M3's own: an S on a line of its own or
/// a move (as pcb2gcode writes it) sets none, and a bare M3 runs at the speed set before (10,000
/// rpm after boot).
fn spindle_gets_speed(code: &str, modal: u8) -> bool {
    firmware_commands(code, modal)
        .iter()
        .map(|command| read_nc_block(command).words)
        .find(|words| words.iter().any(starts_spindle))
        .is_none_or(|words| words.iter().any(|word| word.letter == 'S'))
}

/// A line's last S word, as written, without the spaces it may have after its letter.
fn last_speed(code: &str) -> Option<String> {
    let block = read_nc_block(code);
    let word = block.words.iter().rfind(|word| word.letter == 'S')?;
    Some(format!("S{}", code.get(word.start + 1..word.end)?.trim_start()))
}

/// The line with the speed `speed_code` set added where the firmware reads it with the line's M3
/// or M4: right after it, or else before it (a command a T word starts ends at the first S after
/// its M code), with the motion mode `modal` before the line. None when it reads it in neither
/// place.
fn with_spindle_speed(code: &str, speed_code: &str, modal: u8) -> Option<String> {
    let block = read_nc_block(code);
    let spindle = block.words.iter().find(|word| starts_spindle(word))?;
    let speed = last_speed(speed_code)?;
    let (head, tail) = code.split_at_checked(spindle.end)?;
    let after = format!("{head} {speed}{tail}");
    if spindle_gets_speed(&after, modal) {
        return Some(after);
    }
    let (head, tail) = code.split_at_checked(spindle.start)?;
    let before = format!("{head}{speed} {tail}");
    spindle_gets_speed(&before, modal).then_some(before)
}

/// Refuses a line the Z1 cannot run as written when it has one of these problems.
fn refuse(block: &NcBlock, line: u64, kinds: &[NcBlockProblem], because: &str) -> Result<(), ProgramError> {
    match block.problem {
        Some(problem) if kinds.contains(&problem) => {
            Err(ProgramError::new(format!("Line {line} {}{because}.", problem.text()), Some(line)))
        }
        _ => Ok(()),
    }
}

/// Refuses control characters in the source, and a source over `limit` UTF-8 bytes, whichever
/// comes first.
fn check_source(source: &str, limit: usize) -> Result<(), ProgramError> {
    let bytes = source.as_bytes();
    let reached = bytes.get(..=limit).unwrap_or(bytes);
    if reached.iter().any(|byte| (*byte < 32 && !matches!(byte, 9 | 10 | 13)) || *byte == 127) {
        return Err(ProgramError::new("NC source contains an unsupported control character.", None));
    }
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(())
}

/// The source's lines, split at CR LF, CR or LF, without the empty line after a last line feed;
/// None for more than `limit` lines.
fn source_lines(source: &str, limit: usize) -> Option<Vec<&str>> {
    let mut lines = vec![];
    let mut rest = source;
    loop {
        // Even without a last empty line there are more than `limit`.
        if lines.len() > limit + 1 {
            return None;
        }
        let Some(at) = rest.find(['\r', '\n']) else {
            lines.push(rest);
            break;
        };
        let (line, after) = rest.split_at(at);
        lines.push(line);
        rest = after.strip_prefix("\r\n").or_else(|| after.get(1..)).unwrap_or_default();
    }
    if lines.last() == Some(&"") {
        lines.pop();
    }
    (lines.len() <= limit).then_some(lines)
}

/// The state that carries from line to line while a program is prepared.
#[derive(Debug, Default)]
struct Preparer {
    changes: Vec<ProgramChange>,
    change_count: u64,
    pause_lines: Vec<u64>,
    /// The tool the last T word selected, for an M6 without one.
    selected_tool: Option<f64>,
    /// The line that set the spindle speed last, for an M3 or M4 without one.
    speed_code: Option<String>,
    after_tool_change: bool,
    /// The dispatcher's motion mode before the line (`motion_after`): G0, as after boot, until the
    /// program sets one. It changes only the G a line starting with a coordinate runs as, never
    /// where the line's commands split.
    motion: u8,
}

impl Preparer {
    fn record(&mut self, line: u64, before: &str, after: &str, reason: ChangeReason) {
        self.change_count += 1;
        if self.changes.len() < MAX_REPORTED_CHANGES {
            self.changes.push(ProgramChange {
                line,
                before: before.to_owned(),
                after: after.to_owned(),
                reason,
            });
        }
    }

    /// One source line as the Z1 runs it.
    fn line(&mut self, source: &str, line: u64) -> Result<String, ProgramError> {
        let refused = |message: String| ProgramError::new(message, Some(line));
        // The shared lexer: comments stripped, and M117 text kept verbatim, as data.
        let mut block = read_nc_block(source);
        refuse(&block, line, &[NcBlockProblem::UnmatchedComment, NcBlockProblem::UnclosedComment], "")?;
        let mut code = std::mem::take(&mut block.code);
        if code.is_empty() {
            return Ok(code);
        }
        if code.bytes().any(|byte| byte > 126) {
            return Err(refused(format!("Executable line {line} must use ASCII characters.")));
        }
        refuse(&block, line, &[NcBlockProblem::Checksum], "; export a plain NC file first")?;
        refuse(&block, line, &[NcBlockProblem::BlockDelete], ", which the Z1 firmware skips")?;
        if code.len() > MAX_EXECUTABLE_LINE {
            return Err(refused(format!(
                "Executable line {line} exceeds the firmware's {MAX_EXECUTABLE_LINE}-byte line limit. Shorten the NC block before running."
            )));
        }
        // The dispatcher skips numbered blocks, so the number is removed rather than the block.
        let numbered = line_number_length(&code);
        if numbered > 0 {
            let after = code.get(numbered..).unwrap_or_default().to_owned();
            self.record(line, &code, &after, ChangeReason::LineNumber);
            code = after;
            if code.is_empty() {
                return Ok(code);
            }
        }
        if block.message.is_some() {
            return Ok(code);
        }
        if code.bytes().any(|byte| byte.is_ascii_lowercase()) {
            // Lowercase text is a console command to the firmware, never NC.
            if block.problem.is_some() {
                return Err(refused(format!(
                    "Line {line} is not NC; the Z1 firmware would treat it as a console command."
                )));
            }
            let after = code.to_ascii_uppercase();
            self.record(line, &code, &after, ChangeReason::Case);
            code = after;
        }
        // Text between words that is not NC would reach the firmware as values it guesses.
        if block.problem.is_some() {
            return Err(refused(format!("Line {line} is not a supported plain NC block.")));
        }
        // The Z1 stops for a tool change by hand itself, and the firmware ignores M0: a stop
        // written right after the change would be a second one.
        let stops_for_tool_change = std::mem::take(&mut self.after_tool_change);
        if stops_for_tool_change && bare_stop(&code) {
            self.record(line, &code, "", ChangeReason::ToolChangeStop);
            return Ok(String::new());
        }
        let tool = block.word('T').map(|word| word.value);
        if tool.is_some() {
            self.selected_tool = tool;
        }
        if block.has('M', 6.0) {
            // ATCHandler changes tools only for an M6 with its T word on the same line.
            if tool.is_none() {
                let Some(selected) = self.selected_tool else {
                    return Err(refused(format!(
                        "Line {line} changes tools (M6) without a tool number, which the Z1 ignores. Select the tool with a T word first."
                    )));
                };
                let after = format!("{code} T{}", number_text(selected));
                self.record(line, &code, &after, ChangeReason::ToolNumber);
                code = after;
            }
            self.after_tool_change = true;
        }
        if sets_spindle_speed(&block) {
            self.speed_code = Some(code.clone());
        }
        let respeeded = match &self.speed_code {
            Some(speed_code) if block.words.iter().any(starts_spindle) && !spindle_gets_speed(&code, self.motion) => {
                Some(with_spindle_speed(&code, speed_code, self.motion).ok_or_else(|| {
                    refused(format!(
                        "Line {line} starts the spindle where the Z1 would not read the program's speed with it. Put its M3 or M4 on a line of its own."
                    ))
                })?)
            }
            _ => None,
        };
        if let Some(after) = respeeded {
            self.record(line, &code, &after, ChangeReason::SpindleSpeed);
            code = after;
        }
        if let Some(length) = program_stop(&code) {
            let after = format!("{PROGRAM_PAUSE}{}", code.get(length..).unwrap_or_default());
            self.record(line, &code, &after, ChangeReason::Pause);
            code = after;
        }
        if is_pause(&code) {
            self.pause_lines.push(line);
        }
        if code.len() > MAX_EXECUTABLE_LINE {
            return Err(refused(format!(
                "Line {line} exceeds the firmware's {MAX_EXECUTABLE_LINE}-byte line limit after normalization."
            )));
        }
        if !starts_plain(&code) {
            return Err(refused(format!("Line {line} is not a supported plain NC block.")));
        }
        // The changes above add no G and no M2 or M30, nor put an F first.
        self.motion = motion_after(&block.words, self.motion);
        Ok(code)
    }
}

/// Normalizes NC into exactly what the Z1 player executes, one output line per source line
/// so line numbers stay aligned with Preview. Every semantic rewrite is recorded. A program
/// larger than a file the machine takes is sent as parts (`makera_parts`).
pub fn prepare_makera_program(source: &str) -> Result<PreparedProgram, ProgramError> {
    check_source(source, RUN_PROGRAM_BYTES)?;
    let lines = source_lines(source, RUN_PROGRAM_LINES).ok_or_else(|| {
        ProgramError::new(
            format!("Run supports at most {} source lines.", grouped(RUN_PROGRAM_LINES as u64)),
            None,
        )
    })?;
    let mut preparer = Preparer::default();
    let mut output = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        output.push(preparer.line(line, index as u64 + 1)?);
    }
    if output.iter().all(String::is_empty) {
        return Err(ProgramError::new("The program contains no executable NC blocks.", None));
    }
    let bytes: usize = output.iter().map(|line| line.len() + 1).sum();
    if bytes > RUN_PROGRAM_BYTES {
        return Err(too_large());
    }
    let mut text = String::with_capacity(bytes);
    for line in &output {
        text.push_str(line);
        text.push('\n');
    }
    let parts = makera_parts(&output)?;
    Ok(PreparedProgram {
        text,
        info: ProgramInfo {
            line_count: output.len() as u64,
            bytes: bytes as u64,
            pause_lines: preparer.pause_lines,
            changes: preparer.changes,
            change_count: preparer.change_count,
            parts,
            start: None,
        },
    })
}

/// Whether a prepared program changes tools (M6 with a T word) before it starts the spindle
/// (M3 or M4), which the firmware refuses while no cutting tool is set.
pub fn changes_tool_before_spindle(text: &str) -> bool {
    first_tool_change(text).is_some()
}
