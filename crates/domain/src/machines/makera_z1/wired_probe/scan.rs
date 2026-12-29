//! How the wired probe's previews read any NC file: block by block, and where a
//! machine-coordinate travel puts the probe. Each preview keeps its own track of the units and of
//! where the probe is.

use openspindle_nc::block::{NcWord, read_nc_block};

use crate::anchors::positions::is_anchor_xy;
use crate::geometry::frame::XY;
use openspindle_nc::gcode::{GCodeProgram, MAX_PROGRAM_LINES};

/// A block a preview reads: its one-based line, its words, and its G and M codes in order.
#[derive(Debug, Clone, PartialEq)]
pub struct ScannedBlock {
    pub line: usize,
    pub words: Vec<NcWord>,
    pub g_codes: Vec<f64>,
    pub m_codes: Vec<f64>,
}

/// What one line is to a scan.
enum Step {
    Block(Option<ScannedBlock>),
    Skip,
    End,
}

fn codes(words: &[NcWord], letter: char) -> Vec<f64> {
    words.iter().filter(|word| word.letter == letter).map(|word| word.value).collect()
}

fn step(index: usize, line: &str) -> Step {
    let block = read_nc_block(line);
    if block.problem.is_some() {
        return Step::Block(None);
    }
    if block.message.is_some() || block.words.is_empty() {
        return Step::Skip;
    }
    let m_codes = codes(&block.words, 'M');
    if m_codes.iter().any(|value| *value == 2.0 || *value == 30.0) {
        return Step::End;
    }
    let g_codes = codes(&block.words, 'G');
    Step::Block(Some(ScannedBlock { line: index + 1, words: block.words, g_codes, m_codes }))
}

/// The blocks of a program a preview reads, in order: those with words, but messages (M117), up
/// to the line limit and until the program ends (M2, M30). A line that cannot run as written comes
/// as None; where the probe is is lost there.
pub fn scan_blocks(program: &GCodeProgram) -> impl Iterator<Item = Option<ScannedBlock>> + '_ {
    program
        .lines
        .iter()
        .take(MAX_PROGRAM_LINES)
        .enumerate()
        .map(|(index, line)| step(index, line))
        .take_while(|step| !matches!(step, Step::End))
        .filter_map(|step| match step {
            Step::Block(block) => Some(block),
            Step::Skip | Step::End => None,
        })
}

/// A machine-coordinate travel's words: a line number, G53 G0, axes and a feed.
const TRAVEL_LETTERS: [char; 6] = ['N', 'G', 'X', 'Y', 'Z', 'F'];

/// Whether a block is a machine-coordinate rapid (G53 G0) and nothing else.
pub fn is_machine_travel(block: &ScannedBlock) -> bool {
    block.g_codes == [53.0, 0.0] && block.words.iter().all(|word| TRAVEL_LETTERS.contains(&word.letter))
}

/// Where a complete machine-coordinate travel puts the probe: the machine XY of a G53 G0 with one
/// X and one Y, in the units `scale` gives in millimetres. None for any other block, before the
/// program sets its units (a None scale) and beyond the machine's coordinates.
pub fn travel_target(block: &ScannedBlock, scale: Option<f64>) -> Option<XY> {
    let scale = scale?;
    if !is_machine_travel(block) {
        return None;
    }
    let only = |letter: char| {
        let mut values = block.words.iter().filter(|word| word.letter == letter);
        match (values.next(), values.next()) {
            (Some(word), None) => Some(word.value),
            _ => None,
        }
    };
    let target = [only('X')? * scale, only('Y')? * scale];
    is_anchor_xy(target).then_some(target)
}
