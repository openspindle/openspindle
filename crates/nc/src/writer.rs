//! NC lines as values, and how a program writes them (`NcFormat`). The lines OpenSpindle
//! generates or adds to a program are built here as words, never as text by hand.

use crate::numbers::format_millimetres;
use crate::numbers::{fixed, number_text, parse_number};

/// How a program writes its lines: its codes, its comments and its values.
#[derive(Debug, Clone, Copy)]
pub struct NcFormat {
    /// G codes below 10 with a leading zero, as pcb2gcode writes them: G00, G01.
    pub padded_g_codes: bool,
    /// Comments in parentheses, as pcb2gcode writes them, rather than after a semicolon.
    pub parenthesised_comments: bool,
    /// An axis's, a feed's or a spindle speed's value as text.
    pub number: fn(f64) -> String,
}

/// OpenSpindle's own programs: millimetres to the nanometre (`format_millimetres`).
pub const MILLIMETRES: NcFormat =
    NcFormat { padded_g_codes: false, parenthesised_comments: false, number: format_millimetres };

/// Values as the program they go into had them, the shortest digits that read back.
pub const PLAIN: NcFormat =
    NcFormat { padded_g_codes: false, parenthesised_comments: false, number: number_text };

/// pcb2gcode's programs: two-digit codes, comments in parentheses, and the values OpenSpindle adds
/// to the micrometre (`micrometres`).
pub const PCB2GCODE: NcFormat =
    NcFormat { padded_g_codes: true, parenthesised_comments: true, number: micrometres };

/// A coordinate to the micrometre, without trailing zeros or "-0": a mask program repeats every
/// point of a ring on each lap, so its length is mostly its numbers.
pub fn micrometres(value: f64) -> String {
    let value = if value.abs() < 5e-4 { 0.0 } else { value };
    number_text(parse_number(&fixed(value, 3)) + 0.0)
}

/// A word of a line.
#[derive(Debug, Clone, PartialEq)]
enum Word {
    /// A G or M code, or a number that names something: a tool, a G10's L and P.
    Code(char, f64),
    /// An axis's, a feed's or a spindle speed's value, written as the format writes values.
    Value(char, f64),
    /// A value as another program wrote it, kept as its text.
    Written(char, String),
}

/// One line of NC: its words, and a comment after them or on its own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NcLine {
    words: Vec<Word>,
    comment: Option<String>,
}

impl NcLine {
    /// A line with nothing on it.
    pub fn blank() -> Self {
        Self::default()
    }

    /// A comment on a line of its own.
    pub fn comment(text: impl Into<String>) -> Self {
        Self { words: vec![], comment: Some(text.into()) }
    }

    /// A line starting with the G code `code`.
    pub fn g(code: f64) -> Self {
        Self::default().then_g(code)
    }

    /// A line starting with the M code `code`.
    pub fn m(code: f64) -> Self {
        Self::default().then_m(code)
    }

    /// A line starting with the tool `tool` (T).
    pub fn tool(tool: f64) -> Self {
        Self::default().code('T', tool)
    }

    /// A line of a feed (F) alone, which the moves after it take.
    pub fn feed_rate(feed: f64) -> Self {
        Self::default().feed(feed)
    }

    /// A line of the spindle speed (S).
    pub fn speed(speed: f64) -> Self {
        Self { words: vec![Word::Value('S', speed)], comment: None }
    }

    /// A rapid move (G0).
    pub fn rapid() -> Self {
        Self::g(0.0)
    }

    /// A feed move (G1).
    pub fn linear() -> Self {
        Self::g(1.0)
    }

    /// A rapid move in machine coordinates (G53 G0).
    pub fn machine_rapid() -> Self {
        Self::g(53.0).then_g(0.0)
    }

    /// A feed move in machine coordinates (G53 G1).
    pub fn machine_linear() -> Self {
        Self::g(53.0).then_g(1.0)
    }

    /// A probing move that stops at the touch, or alarms without one (G38.2).
    pub fn probe() -> Self {
        Self::g(38.2)
    }

    /// Absolute distances (G90).
    pub fn absolute() -> Self {
        Self::g(90.0)
    }

    /// Relative distances (G91).
    pub fn relative() -> Self {
        Self::g(91.0)
    }

    /// Work Z of the active coordinate system set to `z` where the tool is (G10 L20 P0).
    pub fn touch_off_z(z: f64) -> Self {
        Self::g(10.0).code('L', 20.0).code('P', 0.0).axis('Z', z)
    }

    /// A pause until the user resumes (M0).
    pub fn pause() -> Self {
        Self::m(0.0)
    }

    /// The program's end (M2).
    pub fn end() -> Self {
        Self::m(2.0)
    }

    /// The line with the G code `code` next.
    pub fn then_g(self, code: f64) -> Self {
        self.code('G', code)
    }

    /// The line with the M code `code` next.
    pub fn then_m(self, code: f64) -> Self {
        self.code('M', code)
    }

    /// The line with the word `letter`, a number that names something, next.
    fn code(mut self, letter: char, value: f64) -> Self {
        self.words.push(Word::Code(letter, value));
        self
    }

    /// The line with the axis `letter` at `value` next.
    pub fn axis(mut self, letter: char, value: f64) -> Self {
        self.words.push(Word::Value(letter, value));
        self
    }

    /// The line with the axis `letter` at the value another program wrote as `text` next.
    pub fn axis_written(mut self, letter: char, text: &str) -> Self {
        self.words.push(Word::Written(letter, text.to_owned()));
        self
    }

    /// The line with the feed (F) next.
    pub fn feed(mut self, feed: f64) -> Self {
        self.words.push(Word::Value('F', feed));
        self
    }

    /// The line with a comment after its words.
    pub fn note(self, text: impl Into<String>) -> Self {
        Self { comment: Some(text.into()), ..self }
    }

    /// The line as `format` writes it.
    pub fn write(&self, format: &NcFormat) -> String {
        let mut parts: Vec<String> = self
            .words
            .iter()
            .map(|word| match word {
                Word::Code('G', code)
                    if format.padded_g_codes && code.fract() == 0.0 && (0.0..10.0).contains(code) =>
                {
                    format!("G{:02}", *code as u8)
                }
                Word::Code(letter, code) => format!("{letter}{}", number_text(*code)),
                Word::Value(letter, value) => format!("{letter}{}", (format.number)(*value)),
                Word::Written(letter, text) => format!("{letter}{text}"),
            })
            .collect();
        if let Some(comment) = &self.comment {
            parts.push(if format.parenthesised_comments {
                format!("( {comment} )")
            } else {
                format!("; {comment}")
            });
        }
        parts.join(" ")
    }
}

/// Lines as `format` writes them, one string each.
pub fn written(lines: &[NcLine], format: &NcFormat) -> Vec<String> {
    lines.iter().map(|line| line.write(format)).collect()
}
