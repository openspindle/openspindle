//! What each operation of a compiled setup sets the machine to as it runs:
//! its spindle speeds and feeds, and whether the vacuum and the spindle air run.

use std::collections::HashMap;

use openspindle_nc::block::{NcWord, read_nc_block};

use super::compile::OperationSpan;
use crate::machines::definition::MachineDefinition;
use openspindle_nc::gcode::GCodeProgram;

/// The lowest and the highest of a set of values.
pub type ValueRange = [f64; 2];

/// The machine's modes that run the vacuum and the spindle air whenever the spindle runs (the
/// setup's vacuum and air blow assists, or what the machine is set to); None when unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpindleLinked {
    pub vacuum: Option<bool>,
    pub spindle_air: Option<bool>,
}

/// What an operation sets the machine to as it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OperationSettings {
    /// The spindle's speeds while it runs, rpm; None when it does not run.
    pub spindle: Option<ValueRange>,
    /// The feeds of its feed moves, mm/min, or of its probing moves when it makes only those, such
    /// as a probing operation; None when it makes neither.
    pub feed: Option<ValueRange>,
    /// Whether the vacuum runs during its moves; None when that depends on an unknown mode.
    pub vacuum: Option<bool>,
    /// Whether the spindle air blows during its moves; None when that depends on an unknown mode.
    pub spindle_air: Option<bool>,
}

fn widen(range: Option<ValueRange>, value: f64) -> ValueRange {
    match range {
        Some([low, high]) => [low.min(value), high.max(value)],
        None => [value, value],
    }
}

fn m_code(words: &[NcWord], codes: &[f64]) -> bool {
    words.iter().any(|word| word.letter == 'M' && codes.contains(&word.value))
}

/// The vacuum as the program's blocks leave it, read once from its start.
struct Vacuum<'a> {
    lines: &'a [String],
    kit: Option<&'a MachineDefinition>,
    linked: SpindleLinked,
    vacuum: Option<bool>,
    applied: usize,
}

impl Vacuum<'_> {
    /// What the blocks up to `line` (one-based), the block on it too, leave the vacuum.
    fn at(&mut self, line: usize) -> Option<bool> {
        while self.applied < line.min(self.lines.len()) {
            let text = &self.lines[self.applied];
            self.applied += 1;
            if !text.contains(['m', 'M']) {
                continue;
            }
            let block = read_nc_block(text);
            if block.problem.is_some() {
                continue;
            }
            let words = &block.words;
            let linked = self.linked.vacuum;
            if let Some(switched) = self.kit.and_then(|kit| kit.switches_vacuum(words)) {
                self.vacuum = Some(switched);
            } else if linked != Some(false) && m_code(words, &[3.0, 4.0]) {
                // The linked state if there is one, else a vacuum that is on, else unset.
                self.vacuum = linked.or(if self.vacuum == Some(true) { Some(true) } else { None });
            } else if linked != Some(false) && m_code(words, &[5.0]) {
                // A linked machine's vacuum is off; otherwise a vacuum that was on becomes unset.
                self.vacuum = if linked == Some(true) {
                    Some(false)
                } else if self.vacuum == Some(true) {
                    None
                } else {
                    self.vacuum
                };
            }
        }
        self.vacuum
    }
}

/// What each operation of a compiled setup sets, by its id, from the setup's program as its
/// machine moves through it (its firmware's moves too): its spindle speeds and feeds, and
/// whether the vacuum and the spindle air run. The vacuum follows the program from its start,
/// where it is off: the machine's own codes switch it (`MachineDefinition::switches_vacuum`), and while
/// its spindle-linked mode is on, every spindle start and stop does. The spindle air blows
/// while the spindle runs with its mode on.
pub fn operation_settings(
    program: &GCodeProgram,
    spans: &[OperationSpan],
    kit: Option<&MachineDefinition>,
    linked: SpindleLinked,
) -> HashMap<String, OperationSettings> {
    let segments = &program.segments;
    let mut vacuum = Vacuum { lines: &program.lines, kit, linked, vacuum: Some(false), applied: 0 };
    let mut settings = HashMap::new();
    let mut index = 0;
    for span in spans {
        let mut spindle: Option<ValueRange> = None;
        let mut feed: Option<ValueRange> = None;
        let mut probing: Option<ValueRange> = None;
        let mut vacuum_runs: Option<bool> = Some(false);
        while let Some(segment) = segments.get(index) {
            if segment.line > span.end_line {
                break;
            }
            index += 1;
            let runs = vacuum.at(segment.line);
            if segment.line < span.start_line {
                continue;
            }
            if segment.spindle > 0.0 {
                spindle = Some(widen(spindle, segment.spindle));
            }
            if segment.probing {
                probing = Some(widen(probing, segment.feed));
            } else if !segment.rapid {
                feed = Some(widen(feed, segment.feed));
            }
            match runs {
                Some(true) => vacuum_runs = Some(true),
                None if vacuum_runs != Some(true) => vacuum_runs = None,
                _ => {}
            }
        }
        vacuum.at(span.end_line);
        settings.insert(
            span.operation_id.clone(),
            OperationSettings {
                spindle,
                feed: feed.or(probing),
                vacuum: vacuum_runs,
                spindle_air: if spindle.is_some() { linked.spindle_air } else { Some(false) },
            },
        );
    }
    settings
}
