//! The files a prepared program is sent as: one with every line when it fits a file,
//! else parts cut before its tool changes.

use openspindle_machine_contract::job::{ProgramPart, RUN_FILE_BYTES, RUN_FILE_LINES};
use openspindle_nc::block::{NcBlock, read_nc_block};
use openspindle_nc::numbers::{fixed, grouped};

use super::dialect::{command_motion, firmware_commands, motion_after};
use crate::firmware::adapter::ProgramError;

const MIB: usize = 1024 * 1024;
const WORK_SYSTEMS: [f64; 9] = [54.0, 55.0, 56.0, 57.0, 58.0, 59.0, 59.1, 59.2, 59.3];

/// What a part must restore at its first line, and whether the spindle runs there.
#[derive(Debug, Clone, Default)]
pub(super) struct State {
    units: Option<f64>,
    distance: Option<f64>,
    plane: Option<f64>,
    work_system: Option<f64>,
    /// The dispatcher's motion mode (G0 to G3), which a line starting with a coordinate moves in.
    motion: Option<u8>,
    /// The F words' numbers as written: the last a G0 read, the seek rate, and the last any other
    /// move read, the feed.
    seek: Option<String>,
    feed: Option<String>,
    spindle_on: bool,
}

/// Modal G words, the rates and the motion mode, as the program had set them before this line.
/// `play` puts the player in G90 and the firmware keeps the rest from the file before, but a part
/// says them itself rather than rely on what ran before it. A G0 or G1 without coordinates sets
/// its rate and the mode and moves nothing. A G2 or G3 is not written: alone, the firmware would
/// arc from where its last arc ended (`arc_milestone`, Robot::append_arc), so a part cut in an
/// arc's mode starts in G1, and its tool change's own G53 G0 moves set the mode again. The spindle
/// speed needs none: a part starts at a tool change, with the spindle stopped, and the dialect has
/// put the speed the program set on the M3 that starts it again.
fn restore(state: &State) -> Vec<String> {
    let mut lines = restore_modes(state);
    lines.extend(motion(state));
    lines
}

/// The modes and rates of `restore`, which move nothing.
pub(super) fn restore_modes(state: &State) -> Vec<String> {
    let modes: Vec<String> = [state.units, state.distance, state.plane, state.work_system]
        .into_iter()
        .flatten()
        .map(|value| format!("G{value}"))
        .collect();
    let mut lines = vec![];
    if !modes.is_empty() {
        lines.push(modes.join(" "));
    }
    if let Some(seek) = &state.seek {
        lines.push(format!("G0 F{seek}"));
    }
    if let Some(feed) = &state.feed {
        lines.push(format!("G1 F{feed}"));
    }
    lines
}

/// The motion mode of `restore`, which a line starting with a coordinate moves in.
pub(super) fn motion(state: &State) -> Option<String> {
    state.motion.map(|motion| if motion == 0 { "G0" } else { "G1" }.to_owned())
}

/// Where the program may be cut: before each tool change (`M6` with its T word, which the
/// dialect has added where the source left it out), with the state at that line, in line order.
/// The Z1 stops the spindle for a tool change anyway, so a part ending there only stops it first.
fn tool_changes<S: AsRef<str>>(lines: &[S]) -> Vec<(u64, State)> {
    let mut cuts = vec![];
    let mut state = State::default();
    for (index, code) in lines.iter().enumerate() {
        let code = code.as_ref();
        let block = read_nc_block(code);
        if block.message.is_none() && block.has('M', 6.0) && block.word('T').is_some() {
            cuts.push((index as u64 + 1, state.clone()));
        }
        follow(&mut state, code, &block);
    }
    cuts
}

/// What the program has set before a 1-based line.
pub(super) fn before_line<S: AsRef<str>>(lines: &[S], line: u64) -> State {
    let mut state = State::default();
    for code in lines.iter().take(line as usize - 1) {
        let code = code.as_ref();
        follow(&mut state, code, &read_nc_block(code));
    }
    state
}

/// What a line sets.
fn follow(state: &mut State, code: &str, block: &NcBlock) {
    if block.message.is_some() {
        return;
    }
    // Command by command, as the firmware runs the line; the mode is G0 after boot.
    for command in firmware_commands(code, state.motion.unwrap_or(0)) {
        let words = read_nc_block(&command).words;
        let modal = state.motion.unwrap_or(0);
        let moves = command_motion(&words, modal);
        for word in &words {
            let value = word.value;
            match word.letter {
                // As written, without the spaces a word may have after its letter.
                'F' if moves.is_some() => {
                    let written = command.get(word.start + 1..word.end).unwrap_or_default().trim_start();
                    let rate = if moves == Some(0) { &mut state.seek } else { &mut state.feed };
                    *rate = Some(written.to_owned());
                }
                'G' if value == 20.0 || value == 21.0 => state.units = Some(value),
                'G' if value == 90.0 || value == 91.0 => state.distance = Some(value),
                'G' if value == 17.0 || value == 18.0 || value == 19.0 => state.plane = Some(value),
                'G' if WORK_SYSTEMS.contains(&value) => state.work_system = Some(value),
                // M2 returns to G54 and G90 (M30 too, in grbl mode).
                'M' if value == 2.0 || value == 30.0 => {
                    state.distance = Some(90.0);
                    state.work_system = Some(54.0);
                }
                _ => {}
            }
        }
        let after = motion_after(&words, modal);
        if moves.is_some() || after != modal {
            state.motion = Some(after);
        }
    }
    if block.has('M', 3.0) || block.has('M', 4.0) {
        state.spindle_on = true;
    }
    // M6 stops the spindle for the change; M2 and M30 stop it too (grbl mode's M5).
    if [5.0, 6.0, 2.0, 30.0].into_iter().any(|code| block.has('M', code)) {
        state.spindle_on = false;
    }
}

fn size(bytes: u64) -> String {
    format!("{} MiB", fixed(bytes as f64 / MIB as f64, 1))
}

/// The files a prepared program is sent as: one with every line when it fits a file, else
/// parts cut before tool changes, each holding as many whole tool changes' work as fits. A
/// part after the first restores the modal state at its cut; a part ending with the spindle
/// on stops it, so the machine reports the part finished and idle.
pub fn makera_parts<S: AsRef<str>>(lines: &[S]) -> Result<Vec<ProgramPart>, ProgramError> {
    makera_parts_from(lines, 1, vec![])
}

/// The files of a program played from a 1-based line, the first led by `lead`.
pub fn makera_parts_from<S: AsRef<str>>(
    lines: &[S],
    first_line: u64,
    lead: Vec<String>,
) -> Result<Vec<ProgramPart>, ProgramError> {
    let (file_bytes, file_lines) = (RUN_FILE_BYTES as u64, RUN_FILE_LINES as u64);
    // Byte offsets of each line in the prepared text, with its line feed.
    let mut offsets = Vec::with_capacity(lines.len() + 1);
    let mut total = 0u64;
    offsets.push(total);
    for line in lines {
        total += line.as_ref().len() as u64 + 1;
        offsets.push(total);
    }
    let count = lines.len() as u64;
    let offset = |line: u64| offsets.get(line as usize).copied().unwrap_or(total);
    let added = |extra: &[String]| extra.iter().map(|line| line.len() as u64 + 1).sum::<u64>();
    // A part's bytes and lines.
    let span = |start: u64, end: u64, before: &[String], after: &[String]| {
        (
            offset(end) - offset(start - 1) + added(before) + added(after),
            before.len() as u64 + (end + 1).saturating_sub(start) + after.len() as u64,
        )
    };
    let fits = |(bytes, lines): (u64, u64)| bytes <= file_bytes && lines <= file_lines;
    let part = |start_line: u64, end_line: u64, before: Vec<String>, after: Vec<String>| ProgramPart {
        bytes: span(start_line, end_line, &before, &after).0,
        start_line,
        end_line,
        before,
        after,
    };
    if fits(span(first_line, count, &lead, &[])) {
        return Ok(vec![part(first_line, count, lead, vec![])]);
    }
    let cuts = tool_changes(lines);
    let stop = vec!["M5".to_owned()];
    let mut parts = vec![];
    let mut start = first_line;
    let mut before = lead;
    loop {
        if fits(span(start, count, &before, &[])) {
            parts.push(part(start, count, before, vec![]));
            return Ok(parts);
        }
        // The furthest tool change the part can reach; parts only grow with their end.
        let first = cuts.partition_point(|(cut, _)| *cut <= start);
        let mut reached = None;
        let mut next = None;
        for (cut, state) in cuts.get(first..).unwrap_or_default() {
            let after: &[String] = if state.spindle_on { &stop } else { &[] };
            if !fits(span(start, cut - 1, &before, after)) {
                next = Some(*cut);
                break;
            }
            reached = Some((cut - 1, state.spindle_on));
        }
        let Some((end, stops)) = reached else {
            let end = next.map_or(count, |cut| cut - 1);
            let (bytes, _) = span(start, end, &before, &[]);
            return Err(ProgramError::new(
                format!(
                    "Lines {}–{} have no tool change between them and make a {} file of {} lines, more than the {} MiB and {} lines the machine takes at once. A program is only split at its tool changes: split that toolpath in your CAM.",
                    grouped(start),
                    grouped(end),
                    size(bytes),
                    grouped((end + 1).saturating_sub(start)),
                    RUN_FILE_BYTES / MIB,
                    grouped(file_lines),
                ),
                Some(start),
            ));
        };
        parts.push(part(start, end, before, if stops { stop.clone() } else { vec![] }));
        start = end + 1;
        before = cuts
            .binary_search_by_key(&start, |(cut, _)| *cut)
            .ok()
            .and_then(|index| cuts.get(index))
            .map(|(_, state)| restore(state))
            .unwrap_or_default();
    }
}
