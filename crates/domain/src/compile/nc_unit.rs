//! Reading one operation's NC for combining it with others: what it may contain,
//! what combining has read of it before a block, and the machine's own blocks beyond plain
//! three-axis machining (`NcGrammar`). What the NC has set is the interpreter's (`modal_state`).

use std::collections::HashSet;

use openspindle_nc::block::{NcBlockProblem, NcWord, read_nc_block};

use crate::machines::definition::MachineDefinition;
use crate::operations::operation::ProbingTask;
use openspindle_nc::codes::{
    DWELL, SPINDLE_CLOCKWISE, SPINDLE_COUNTERCLOCKWISE, TOOL_CHANGE, is_code, is_moving, is_program_end,
};
use openspindle_nc::gcode::{MAX_PROGRAM_LINES, source_lines};
use openspindle_nc::modal_state::{ModalState, initial_modal_state, next_modal_state};
use openspindle_nc::numbers::number_text;

/// The probing an operation's NC may do, with a probe active: none (None), or the probing
/// operation's task: a height grid, a touch-off that sets work Z, an outline traced without
/// touching or a corner or centre found with the 3D probe to set the work origin. The machine's
/// machine definition says which of its blocks each may hold.
pub type NcProbing = Option<ProbingTask>;

/// What an operation's NC may contain beyond plain three-axis machining.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcPolicy {
    pub probing: NcProbing,
    /// Whether the operation probes from a stored anchor, and so may clear earlier height
    /// compensation before it travels there.
    pub anchored_probing: bool,
}

pub const PLAIN_NC: NcPolicy = NcPolicy { probing: None, anchored_probing: false };

/// A line of an operation's NC, read for combining.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitLine {
    pub original: String,
    pub words: Vec<NcWord>,
    /// Offset of a `%` delimiter to drop when combining.
    pub delimiter: Option<usize>,
}

/// An operation's NC, read for combining, and the tools it selects in the order it first does.
#[derive(Debug, Clone, PartialEq)]
pub struct NcUnit {
    pub lines: Vec<UnitLine>,
    pub tools: Vec<i64>,
}

/// Why an operation's NC does not combine, and on which of its 1-based lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcProblem {
    pub line: usize,
    pub message: String,
}

/// What combining has read of an operation's NC before a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcUnitState {
    pub policy: NcPolicy,
    pub active_tool: Option<i64>,
    pub spindle_running: bool,
    /// Millimetres (G21) rather than inches, and absolute distances (G90) rather than relative.
    pub metric: bool,
    pub absolute: bool,
    /// How many grids the operation has probed, and how many touches it has made.
    pub grids: usize,
    pub touches: usize,
}

/// What one of a machine's own blocks changes of that state; None (false) leaves it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NcBlockEffect {
    /// The motion mode after it; Some(None) when later coordinates must select their own.
    pub motion: Option<Option<u8>>,
    pub absolute: Option<bool>,
    /// It probes a grid, or touches the surface.
    pub grid: bool,
    pub touch: bool,
    /// It parks the machine (`NcParking`): nothing may move after it.
    pub park: bool,
}

/// A machine's own blocks beyond plain three-axis machining, such as its probe's routines and its
/// park, as combining operations reads them: what one does where it is, or why it is refused
/// there; None for a block that is not one of them (`MachineDefinition::read_nc_block`).
pub type NcGrammar = fn(&[NcWord], &NcUnitState) -> Option<Result<NcBlockEffect, String>>;

/// The blocks that park a machine, as the CAM made for it ends its programs
/// (`MachineDefinition::is_park`). A program may park only after its last move.
pub trait NcParking {
    fn is_park(&self, words: &[NcWord]) -> bool;
}

impl NcParking for MachineDefinition {
    fn is_park(&self, words: &[NcWord]) -> bool {
        (self.is_park)(words)
    }
}

// What combining takes, deliberately limited to three-axis lines and arcs, in any plane, as the
// preview draws them. Offsets, compensation, canned cycles, macros and subprograms need a real
// postprocessor. Every operation starts in G17 again (`boundary` in compile.rs), so a plane it
// selects ends with it.
const G_CODES: [f64; 14] = [0.0, 1.0, 2.0, 3.0, 4.0, 17.0, 18.0, 19.0, 20.0, 21.0, 54.0, 90.0, 91.0, 94.0];
const M_CODES: [f64; 11] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 30.0];
const LETTERS: [char; 14] = ['G', 'M', 'X', 'Y', 'Z', 'I', 'J', 'K', 'R', 'F', 'S', 'T', 'N', 'P'];

/// Whether a word, as its line writes it, is plain: its letter and number with nothing but
/// spaces between them, no comment inside it.
fn is_plain_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(['(', ')'])
}

/// A word as messages name it: `G28`.
fn code_text(word: &NcWord) -> String {
    format!("{}{}", word.letter, number_text(word.value))
}

/// A block's codes as messages name them, without its line number: `G28` for `N130 G28`.
fn codes_of(words: &[NcWord]) -> String {
    words.iter().filter(|word| word.letter != 'N').map(code_text).collect::<Vec<_>>().join(" ")
}

/// Where a program parks at its end: the blocks that park the machine after its last move and
/// before its end (M2/M30), as the offsets their lines start and end at, the last first. Only
/// the program's tail is read.
fn closing_parks(nc: &str, machine: &(impl NcParking + ?Sized)) -> Vec<(usize, usize)> {
    let bytes = nc.as_bytes();
    let mut parks = vec![];
    let mut end = bytes.len();
    loop {
        let mut start = end;
        while start > 0 && bytes[start - 1] != b'\n' && bytes[start - 1] != b'\r' {
            start -= 1;
        }
        let block = read_nc_block(&nc[start..end]);
        // A line that cannot run is not read past.
        if block.problem.is_some() {
            break;
        }
        if !block.words.is_empty() && block.message.is_none() {
            if machine.is_park(&block.words) {
                parks.push((start, end));
            } else {
                // A park after the program's end never runs.
                if block.words.iter().any(is_program_end) {
                    parks.clear();
                }
                if block.words.iter().any(is_moving) {
                    break;
                }
            }
        }
        if start == 0 {
            break;
        }
        end = start - 1;
        if bytes[end] == b'\n' && end > 0 && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    parks
}

/// The codes of the park a program closes with after its last move, as messages name them (`G28`
/// on the Z1); None when it closes with none.
pub fn closing_park_codes(nc: &str, machine: &(impl NcParking + ?Sized)) -> Option<String> {
    // The park that ends the program; they are listed from the last.
    let &(start, end) = closing_parks(nc, machine).first()?;
    Some(codes_of(&read_nc_block(&nc[start..end]).words))
}

/// The program without its closing park: those lines are left empty, so the others keep their
/// numbers.
pub fn without_closing_park(nc: &str, machine: &(impl NcParking + ?Sized)) -> String {
    let mut result = nc.to_owned();
    // From the last, so the offsets of the ones before stay.
    for (start, end) in closing_parks(nc, machine) {
        result.replace_range(start..end, "");
    }
    result
}

/// What reading an operation's NC has read so far.
struct Reader<G> {
    policy: NcPolicy,
    combined: bool,
    grammar: G,
    tools: Vec<i64>,
    seen_tools: HashSet<i64>,
    ended: bool,
    /// What its blocks have set, as the interpreter reads them, and as the machine's own blocks
    /// leave the motion and distance modes (`NcBlockEffect`).
    state: ModalState,
    grids: usize,
    touches: usize,
    /// The program's first park, which nothing may move after: its line and codes.
    parked: Option<(usize, String)>,
}

impl<G> Reader<G>
where
    G: Fn(&[NcWord], &NcUnitState) -> Option<Result<NcBlockEffect, String>>,
{
    fn read_line(&mut self, original: &str, line: usize) -> Result<UnitLine, String> {
        let block = read_nc_block(original);
        let empty = |delimiter| UnitLine { original: original.to_owned(), words: vec![], delimiter };
        match block.problem {
            Some(NcBlockProblem::UnmatchedComment) => {
                return Err("Unmatched comment delimiter; correct the source before combining it.".into());
            }
            Some(NcBlockProblem::UnclosedComment) => {
                return Err("Unclosed comment; correct the source before combining it.".into());
            }
            _ => {}
        }
        if block.delimiter.is_some() {
            return Ok(empty(block.delimiter));
        }
        if block.code.is_empty() {
            return Ok(empty(None));
        }
        if self.ended {
            return Err(
                "Executable content follows M2/M30. Split or correct the source before combining it.".into(),
            );
        }
        match block.problem {
            Some(NcBlockProblem::BlockDelete) => {
                return Err("Optional blocks cannot be combined safely.".into());
            }
            Some(NcBlockProblem::Checksum) => {
                return Err("Checksummed NC cannot be rewritten safely.".into());
            }
            _ => {}
        }
        // M117 text is display data, including any apparent T/M2 words in the message.
        if block.message.is_some() {
            return Ok(empty(None));
        }
        if block.problem.is_some() {
            return Err(
                "Only plain NC words can be combined; macros, checksums and control flow are unsupported."
                    .into(),
            );
        }
        let words = &block.words;
        if words.iter().any(|word| !is_plain_word(original.get(word.start..word.end).unwrap_or(""))) {
            return Err("Comments inside a numeric word cannot be rewritten safely.".into());
        }
        if let Some((parked_line, codes)) = &self.parked
            && words.iter().any(is_moving)
        {
            return Err(format!(
                "The machine moves after parking ({codes}) on line {parked_line}; a program may park only after its last move."
            ));
        }
        // The machine's own blocks: its probe's routines, its park and modes its firmware ignores.
        let state = NcUnitState {
            policy: self.policy,
            active_tool: self.state.active_tool.map(|tool| tool as i64),
            spindle_running: self.state.spindle_on,
            metric: self.state.units != Some(20),
            absolute: self.state.distance != Some(91),
            grids: self.grids,
            touches: self.touches,
        };
        if let Some(own) = (self.grammar)(words, &state) {
            let effect = own?;
            if let Some(motion) = effect.motion {
                self.state.motion = motion;
            }
            if let Some(absolute) = effect.absolute {
                self.state.distance = Some(if absolute { 90 } else { 91 });
            }
            if effect.grid {
                self.grids += 1;
            }
            if effect.touch {
                self.touches += 1;
            }
            if effect.park && self.parked.is_none() {
                self.parked = Some((line, codes_of(words)));
            }
            return Ok(UnitLine { original: original.to_owned(), words: block.words, delimiter: None });
        }
        let mut seen: Vec<char> = vec![];
        for word in words {
            let NcWord { letter, value, .. } = *word;
            if !LETTERS.contains(&letter)
                || (letter == 'G' && !G_CODES.contains(&value))
                || (letter == 'M' && !M_CODES.contains(&value))
            {
                return Err(format!(
                    "{} is unsupported when combining operations. Export plain three-axis NC without offsets, compensation, cycles or subprograms.",
                    code_text(word)
                ));
            }
            if letter != 'G' && letter != 'M' && seen.contains(&letter) {
                return Err(format!("Repeated {letter} words are ambiguous."));
            }
            seen.push(letter);
            match letter {
                'T' => {
                    if value.fract() != 0.0 || !(0.0..=999_999.0).contains(&value) {
                        return Err("Tool numbers must be integers from 0 through 999999.".into());
                    }
                    let tool = value as i64;
                    if self.seen_tools.insert(tool) {
                        self.tools.push(tool);
                    }
                }
                'F' if value <= 0.0 => return Err("Feed must be greater than zero.".into()),
                'S' if value < 0.0 => return Err("Spindle speed cannot be negative.".into()),
                _ => {}
            }
        }
        let after = next_modal_state(&self.state, &block);
        if let Some(end_index) = words.iter().position(is_program_end) {
            if end_index != words.len() - 1 {
                return Err(
                    "Executable words follow M2/M30 in this block; split or correct the source.".into()
                );
            }
            self.ended = true;
        }
        for word in words.iter().filter(|word| word.letter == 'M') {
            if word.value == TOOL_CHANGE && after.selected_tool.is_none() {
                return Err("M6 needs an explicit tool number within this operation.".into());
            }
            let starts = word.value == SPINDLE_CLOCKWISE || word.value == SPINDLE_COUNTERCLOCKWISE;
            if self.combined && starts && after.spindle_speed.is_none() {
                return Err("Set spindle speed with S before starting it in each operation.".into());
            }
        }
        let dwell = words.iter().any(|word| is_code(word, 'G', DWELL));
        if words.iter().any(is_moving) && !dwell {
            let Some(motion) = after.motion else {
                return Err("Select G0, G1, G2 or G3 before coordinates in each operation.".into());
            };
            let only_rapid_z =
                motion == 0 && !words.iter().any(|word| ['X', 'Y', 'I', 'J', 'R'].contains(&word.letter));
            if self.combined && !only_rapid_z && after.active_tool.is_none() {
                return Err("Select a tool with T and M6 before machining in each operation.".into());
            }
            if self.combined && motion != 0 && after.feed.is_none() {
                return Err("Set feed with F before cutting in each operation.".into());
            }
        }
        self.state = after;
        Ok(UnitLine { original: original.to_owned(), words: block.words, delimiter: None })
    }
}

/// Reads one operation's NC for combining with others. Anything that could not be rewritten
/// safely (macros, checksums, unsupported codes, missing tool/feed/speed setup when several
/// operations are combined) is reported with its line instead of being guessed. Blocks beyond
/// plain three-axis machining are the machine's to read (`grammar`): its probing, its park and
/// the modes its firmware ignores.
pub fn read_nc_unit(
    nc: &str,
    policy: NcPolicy,
    combined: bool,
    grammar: impl Fn(&[NcWord], &NcUnitState) -> Option<Result<NcBlockEffect, String>>,
) -> Result<NcUnit, NcProblem> {
    let source = source_lines(nc);
    if source.len() > MAX_PROGRAM_LINES {
        return Err(NcProblem { line: 1, message: "Too many source lines to combine.".into() });
    }
    let mut reader = Reader {
        policy,
        combined,
        grammar,
        tools: vec![],
        seen_tools: HashSet::new(),
        ended: false,
        state: initial_modal_state(),
        grids: 0,
        touches: 0,
        parked: None,
    };
    let mut lines = Vec::with_capacity(source.len());
    for (index, original) in source.iter().enumerate() {
        match reader.read_line(original, index + 1) {
            Ok(line) => lines.push(line),
            Err(message) => return Err(NcProblem { line: index + 1, message }),
        }
    }
    Ok(NcUnit { lines, tools: reader.tools })
}

/// Why combining operations refuses a block, as a plain operation would write it once it has
/// selected its tool, spindle speed and feed; None when it takes the block. The G-code glossary
/// tells by it which codes combine.
pub fn combine_refusal(
    block: &str,
    grammar: impl Fn(&[NcWord], &NcUnitState) -> Option<Result<NcBlockEffect, String>>,
) -> Option<String> {
    let nc = ["G21 G90 G17", "T1 M6", "S10000 M3", "G0 X0 Y0 Z5", "G1 Z5 F500", block].join("\n");
    read_nc_unit(&nc, PLAIN_NC, true, grammar).err().map(|problem| problem.message)
}
