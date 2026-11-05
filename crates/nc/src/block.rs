//! The NC lexer every reader shares, so the preview, combining operations and
//! preparing a program for Run read a line the same way and refuse the same lines. It reads one
//! line (a block): its comments, in parentheses or from a semicolon to the end of the line; its
//! words, a letter of either case and a number, optionally spaced; M117's display text; a `%`
//! program delimiter; and whether the line can run as written.
//!
//! Offsets are byte offsets into the line, where the reader counts UTF-16 units;
//! they differ only on lines with characters outside ASCII.

use serde::{Deserialize, Serialize};

/// A word of a block, with where it is in its line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NcWord {
    /// Upper case.
    pub letter: char,
    pub value: f64,
    /// The offset of its letter in the line, and the offset after its last digit.
    pub start: usize,
    pub end: usize,
}

/// Why a line cannot run as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NcBlockProblem {
    UnclosedComment,
    UnmatchedComment,
    Checksum,
    BlockDelete,
    Syntax,
    Number,
}

impl NcBlockProblem {
    /// The problem as the end of a sentence about its line: "Line 12 has an unclosed comment".
    pub fn text(self) -> &'static str {
        match self {
            Self::UnclosedComment => "has an unclosed comment",
            Self::UnmatchedComment => "has an unmatched comment delimiter",
            Self::Checksum => "uses a transport checksum",
            Self::BlockDelete => "is a block-delete line",
            Self::Syntax => "holds text that is not NC words",
            Self::Number => "has a number out of range",
        }
    }
}

/// One line of NC, read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NcBlock {
    /// The line without its comments, trimmed: what runs. Empty for a blank line, a comment and
    /// a `%` delimiter; an M117 line written first on its line is kept whole, its text included.
    pub code: String,
    /// Its words; a message holds only its line number and M117.
    pub words: Vec<NcWord>,
    /// M117's display text, up to any comment; None for other blocks.
    pub message: Option<String>,
    /// Where the line's `%` program delimiter is; None when it is not one.
    pub delimiter: Option<usize>,
    /// Why the line cannot run as written; None when it can.
    pub problem: Option<NcBlockProblem>,
}

impl NcBlock {
    fn problem(problem: NcBlockProblem) -> Self {
        Self { problem: Some(problem), ..Self::default() }
    }

    /// Its first word with `letter`.
    pub fn word(&self, letter: char) -> Option<&NcWord> {
        self.words.iter().find(|word| word.letter == letter)
    }

    /// Whether it holds the word `letter` `value`, as M6 or G28.
    pub fn has(&self, letter: char, value: f64) -> bool {
        self.words.iter().any(|word| word.letter == letter && word.value == value)
    }
}

/// Whitespace: Unicode's, and the byte order mark.
pub fn is_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

/// The length of `text`'s leading whitespace.
fn indent(text: &str) -> usize {
    text.len() - text.trim_start_matches(is_space).len()
}

/// The length of the ASCII digits `text` starts with.
fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// The length of the number `text` starts with: `[+-]?(\d+(\.\d*)?|\.\d+)`; 0 without one.
fn number_length(text: &[u8]) -> usize {
    let sign = usize::from(matches!(text.first(), Some(b'+' | b'-')));
    let rest = &text[sign..];
    let whole = digits(rest);
    let length = if whole > 0 {
        if rest.get(whole) == Some(&b'.') { whole + 1 + digits(&rest[whole + 1..]) } else { whole }
    } else if rest.first() == Some(&b'.') {
        let fraction = digits(&rest[1..]);
        if fraction == 0 { return 0 } else { 1 + fraction }
    } else {
        return 0;
    };
    sign + length
}

/// The length of the leading line number, `[Nn]\d+`; 0 without one.
fn line_number_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    if matches!(bytes.first(), Some(b'N' | b'n')) {
        let count = digits(&bytes[1..]);
        if count > 0 { 1 + count } else { 0 }
    } else {
        0
    }
}

/// The M117 keyword after an optional line number at the start of `text`, whose rest of the line
/// is text to display: `^(?:[Nn]\d+\s*)?M0*117(?=\s|$)`.
fn message_keyword(text: &str) -> Option<&str> {
    let number = line_number_length(text);
    let start = if number > 0 { number + indent(&text[number..]) } else { 0 };
    let rest = text[start..].strip_prefix('M')?;
    let zeros = rest.bytes().take_while(|byte| *byte == b'0').count();
    let rest = rest[zeros..].strip_prefix("117")?;
    let end = start + 1 + zeros + 3;
    (rest.is_empty() || rest.starts_with(is_space)).then(|| &text[..end])
}

/// Whether `text` ends in a transport checksum: `\*\s*\d+\s*$`.
fn has_checksum(text: &str) -> bool {
    let rest = text.trim_end_matches(is_space);
    let without_digits = rest.trim_end_matches(|character: char| character.is_ascii_digit());
    without_digits.len() < rest.len() && without_digits.trim_end_matches(is_space).ends_with('*')
}

/// The line without its comments, and where its characters are in the line: the starts of each
/// run of kept characters, as pairs of their offset in the code and in the line. None runs when
/// no comment was removed.
struct Uncommented<'a> {
    code: std::borrow::Cow<'a, str>,
    runs: Option<Vec<(usize, usize)>>,
}

fn uncommented(line: &str) -> Result<Uncommented<'_>, NcBlockProblem> {
    if !line.contains([';', '(', ')']) {
        return Ok(Uncommented { code: line.into(), runs: None });
    }
    let mut runs = vec![];
    let mut code = String::new();
    let mut depth = 0usize;
    let mut kept_end = None;
    for (index, character) in line.char_indices() {
        match character {
            ';' if depth == 0 => break,
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1).ok_or(NcBlockProblem::UnmatchedComment)?,
            _ if depth == 0 => {
                if kept_end != Some(index) {
                    runs.push((code.len(), index));
                }
                code.push(character);
                kept_end = Some(index + character.len_utf8());
            }
            _ => {}
        }
    }
    if depth > 0 {
        return Err(NcBlockProblem::UnclosedComment);
    }
    Ok(Uncommented { code: code.into(), runs: Some(runs) })
}

/// Where an offset of the code is in the line.
fn in_line(runs: Option<&[(usize, usize)]>, index: usize) -> usize {
    let Some(runs) = runs else { return index };
    let run = runs.iter().rev().find(|(start, _)| *start <= index).or(runs.first());
    run.map_or(index, |(code, line)| line + index - code)
}

/// The words of the code and whether text other than words is left between them.
fn read_words(code: &str, runs: Option<&[(usize, usize)]>) -> (Vec<NcWord>, bool) {
    let bytes = code.as_bytes();
    let mut words = vec![];
    let mut residue = false;
    let mut next = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_alphabetic() {
            let spaced = index + 1 + indent(&code[index + 1..]);
            let length = number_length(&bytes[spaced..]);
            if length > 0 {
                let end = spaced + length;
                if !code[next..index].trim_matches(is_space).is_empty() {
                    residue = true;
                }
                words.push(NcWord {
                    letter: char::from(bytes[index].to_ascii_uppercase()),
                    value: code[spaced..end].parse().unwrap_or(f64::NAN),
                    start: in_line(runs, index),
                    end: in_line(runs, end - 1) + 1,
                });
                next = end;
                index = end;
                continue;
            }
        }
        index += 1;
    }
    if !code[next..].trim_matches(is_space).is_empty() {
        residue = true;
    }
    (words, residue)
}

/// A line of M117, whose text is data, even when it holds NC words or comment delimiters.
fn message_block(code: &str, runs: Option<&[(usize, usize)]>, offset: usize, keyword: &str) -> NcBlock {
    let at = |index: usize| in_line(runs, offset + index);
    let mut words = vec![];
    let number = line_number_length(keyword);
    if number > 0 {
        words.push(NcWord {
            letter: 'N',
            value: keyword[1..number].parse().unwrap_or(f64::NAN),
            start: at(0),
            end: at(number - 1) + 1,
        });
    }
    words.push(NcWord {
        letter: 'M',
        value: 117.0,
        start: at(keyword.rfind('M').unwrap_or(0)),
        end: at(keyword.len() - 1) + 1,
    });
    let text = code[keyword.len()..].trim_start_matches(is_space);
    let message = text.split([';', '(']).next().unwrap_or("").trim_end_matches(is_space);
    NcBlock {
        code: code.to_owned(),
        words,
        message: Some(message.to_owned()),
        delimiter: None,
        problem: has_checksum(code).then_some(NcBlockProblem::Checksum),
    }
}

/// Reads one line of NC.
pub fn read_nc_block(line: &str) -> NcBlock {
    let whole = line.trim_matches(is_space);
    if let Some(keyword) = message_keyword(whole) {
        return message_block(whole, None, indent(line), keyword);
    }
    let read = match uncommented(line) {
        Ok(read) => read,
        Err(problem) => return NcBlock::problem(problem),
    };
    let runs = read.runs.as_deref();
    let code = read.code.trim_matches(is_space);
    if code.is_empty() {
        return NcBlock::default();
    }
    let offset = indent(&read.code);
    if code == "%" {
        let at = read.code.find('%').unwrap_or(0);
        return NcBlock { delimiter: Some(in_line(runs, at)), ..NcBlock::default() };
    }
    let problem = |kind| NcBlock { code: code.to_owned(), ..NcBlock::problem(kind) };
    if has_checksum(code) {
        return problem(NcBlockProblem::Checksum);
    }
    if code.starts_with('/') {
        return problem(NcBlockProblem::BlockDelete);
    }
    if let Some(keyword) = message_keyword(code) {
        return message_block(code, runs, offset, keyword);
    }
    let (words, residue) = read_words(&read.code, runs);
    if residue {
        return problem(NcBlockProblem::Syntax);
    }
    if words.iter().any(|word| !word.value.is_finite()) {
        return problem(NcBlockProblem::Number);
    }
    NcBlock { code: code.to_owned(), words, message: None, delimiter: None, problem: None }
}

/// The tool a program changes to (M6, to its T word or the last one selected) before it starts
/// the spindle (M3 or M4); None when it starts the spindle first or never changes tools.
pub fn first_tool_change(text: &str) -> Option<f64> {
    let mut selected = None;
    for line in text.split('\n') {
        let block = read_nc_block(line);
        if block.message.is_some() {
            continue;
        }
        if block.has('M', 3.0) || block.has('M', 4.0) {
            return None;
        }
        if let Some(tool) = block.word('T') {
            selected = Some(tool.value);
        }
        if block.has('M', 6.0) && selected.is_some() {
            return selected;
        }
    }
    None
}
