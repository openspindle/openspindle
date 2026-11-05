//! Excellon drill files.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use openspindle_nc::numbers::{parse_number, trim_space};

/// `/^\s*M48\s*$/im`: a header line.
pub(crate) static HEADER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?imR)^\s*M48\s*$").ok());
static TOOL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^T([0-9]+)([^\r\n\u{2028}\u{2029}]*)$").ok());
static DIAMETER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"C([0-9]*\.?[0-9]+)").ok());

/// Whether a drill file has a header (M48 on a line of its own).
pub(crate) fn has_header(content: &str) -> bool {
    HEADER.as_ref().is_some_and(|header| header.is_match(content))
}

/// The lines of a file, as `split(/\r?\n/)` makes them.
pub(crate) fn file_lines(content: &str) -> impl Iterator<Item = &str> {
    content.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line))
}

/// A line's code: without its comment (`;` to the end of the line), trimmed, in upper case.
pub(crate) fn line_code(line: &str) -> String {
    let code = match line.find(';') {
        // `.` stops at a line terminator.
        Some(start) => {
            let rest = &line[start..];
            let end = rest.find(['\r', '\u{2028}', '\u{2029}']).map_or(line.len(), |end| start + end);
            format!("{}{}", &line[..start], &line[end..])
        }
        None => line.to_owned(),
    };
    trim_space(&code).to_uppercase()
}

/// A distinct hole size: a diameter, or a tool without one, by its number.
#[derive(PartialEq, Eq, Hash)]
enum HoleSize {
    Diameter(u64),
    Tool(String),
}

/// How many hole sizes an Excellon drill file makes: the distinct diameters of the tools its
/// body selects. pcb2gcode drills the tools of one size together, so drilling takes one drill
/// per size.
pub fn hole_size_count(content: &str) -> usize {
    let mut diameters: HashMap<u64, f64> = HashMap::new();
    let mut selected: Vec<f64> = vec![];
    let mut seen: HashSet<u64> = HashSet::new();
    // The header (M48 up to % or M95) defines tools and the body selects them; a file without
    // a header does both in its body.
    let mut body = !has_header(content);
    for line in file_lines(content) {
        let code = line_code(line);
        if !body && (code == "%" || code == "M95") {
            body = true;
        }
        let Some(tool) = TOOL.as_ref().and_then(|pattern| pattern.captures(&code)) else { continue };
        let number = parse_number(tool.get(1).map_or("", |digits| digits.as_str()));
        let rest = tool.get(2).map_or("", |rest| rest.as_str());
        if let Some(diameter) = DIAMETER.as_ref().and_then(|pattern| pattern.captures(rest)) {
            diameters
                .insert(number.to_bits(), parse_number(diameter.get(1).map_or("", |value| value.as_str())));
        }
        if body && number > 0.0 && seen.insert(number.to_bits()) {
            selected.push(number);
        }
    }
    let sizes: HashSet<HoleSize> = selected
        .iter()
        .map(|number| match diameters.get(&number.to_bits()) {
            Some(diameter) => HoleSize::Diameter((diameter + 0.0).to_bits()),
            None => HoleSize::Tool(format!("T{}", openspindle_nc::numbers::number_text(*number))),
        })
        .collect();
    sizes.len()
}
