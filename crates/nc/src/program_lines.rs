//! A program read line by line, and edits to its words. Word offsets are the
//! byte offsets the contract's `read_nc_block` gives.

use crate::block::{NcBlock, NcWord, read_nc_block};

use crate::gcode::source_lines;
use crate::numbers::number_text;

/// A program as it is read line by line: its lines, and each line's block.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProgramLines {
    pub lines: Vec<String>,
    pub blocks: Vec<NcBlock>,
}

pub fn program_lines(text: &str) -> ProgramLines {
    let lines = source_lines(text);
    let blocks = lines.iter().map(|line| read_nc_block(line)).collect();
    ProgramLines { lines, blocks }
}

/// A word to replace by `text`, or remove for "".
#[derive(Debug, Clone, PartialEq)]
pub struct WordEdit {
    pub word: NcWord,
    pub text: String,
}

/// `text[start..end]` as JavaScript's `slice` takes it: clamped to the text; empty where the
/// offsets do not fall between characters.
fn slice(text: &str, start: usize, end: usize) -> &str {
    let end = end.min(text.len());
    text.get(start.min(end)..end).unwrap_or("")
}

/// A line with words replaced, each by its text or, for "", removed with the space before it.
pub fn edit_words(line: &str, edits: &[WordEdit]) -> String {
    let mut result = line.to_owned();
    let mut ordered: Vec<&WordEdit> = edits.iter().collect();
    // From the end, so earlier words keep their positions.
    ordered.sort_by_key(|edit| std::cmp::Reverse(edit.word.start));
    for WordEdit { word, text } in ordered {
        if !text.is_empty() {
            result =
                format!("{}{text}{}", slice(&result, 0, word.start), slice(&result, word.end, usize::MAX));
            continue;
        }
        let bytes = result.as_bytes();
        let mut start = word.start.min(bytes.len());
        while start > 0 && bytes[start - 1] == b' ' {
            start -= 1;
        }
        let mut end = word.end;
        // A word first on its line takes the space after it instead.
        if start == 0 {
            while bytes.get(end) == Some(&b' ') {
                end += 1;
            }
        }
        result = format!("{}{}", slice(&result, 0, start), slice(&result, end, usize::MAX));
    }
    result
}

/// The one-based lines whose block holds a word `matches` accepts.
pub fn lines_with(program: &ProgramLines, matches: impl Fn(&NcWord, &NcBlock) -> bool) -> Vec<usize> {
    program
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.problem.is_none() && block.words.iter().any(|word| matches(word, block)))
        .map(|(index, _)| index + 1)
        .collect()
}

/// Every line with the words `matches` accepts removed from it.
pub fn drop_words(program: &ProgramLines, matches: impl Fn(&NcWord, &NcBlock) -> bool) -> Vec<String> {
    program
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let Some(block) = program.blocks.get(index).filter(|block| block.problem.is_none()) else {
                return line.clone();
            };
            let edits: Vec<WordEdit> = block
                .words
                .iter()
                .filter(|word| matches(word, block))
                .map(|word| WordEdit { word: *word, text: String::new() })
                .collect();
            if edits.is_empty() { line.clone() } else { edit_words(line, &edits) }
        })
        .collect()
}

/// A code as programs write it: "G91.1", "M4".
pub fn code_of(word: &NcWord) -> String {
    format!("{}{}", word.letter, number_text(word.value))
}

/// Lines as a sentence names them: "line 8", "lines 8, 12 and 3 more".
pub fn lines_text(lines: &[usize]) -> String {
    let join = |lines: &[usize]| lines.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
    if let [line] = lines {
        return format!("line {line}");
    }
    let more = lines.len().saturating_sub(3);
    if more > 0 {
        return format!("lines {} and {more} more", join(&lines[..3]));
    }
    let (last, before) = match lines.split_last() {
        Some((last, before)) => (last.to_string(), before),
        None => ("undefined".to_owned(), lines),
    };
    format!("lines {} and {last}", join(before))
}
