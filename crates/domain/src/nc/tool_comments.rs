//! The tools a program describes in its comments.

use std::collections::HashMap;
use std::sync::LazyLock;

use openspindle_machine_contract::primitives::utf16_length;
use regex::Regex;

use crate::nc::cam_markers::{CamMarkers, ProgramTool, ProgramTools};
use openspindle_nc::gcode::source_lines;
use openspindle_nc::numbers::{parse_number, trim_space};

/// JavaScript's `\s`, as a regex class.
const SPACE: &str =
    r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

/// JavaScript's `.`: anything but a line terminator.
const ANY: &str = r"[^\n\r\x{2028}\x{2029}]";

fn regex(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

/// Tool kinds as Autodesk Fusion names them in its posts' comments, which libraries use too.
static FUSION_KINDS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(
        r"(?i-u)^(?:flat|ball|bull nose|lollipop|tapered|radius|chamfer|face|slot|dovetail|thread|form|boring|reamer|tap|counter bore|counter sink|spot|center|drill|engrave|probe|barrel|lens|oval)\b",
    )
});

/// A comment, or the rest of a line after `;`.
static COMMENTS: LazyLock<Option<Regex>> = LazyLock::new(|| regex(&format!(r"\([^)]*\)|;{ANY}*$")));

/// What separates a tool comment's parts: " - ".
static PART_BREAK: LazyLock<Option<Regex>> = LazyLock::new(|| regex(&format!("{SPACE}+-{SPACE}+")));

/// A dimension such as "D=3.175".
static FIELD: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"(?-u:\b)([A-Z]{1,4})=(-?[0-9]*\.?[0-9]+)"));

/// The dimensions after a tool's name.
static DIMENSIONS: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(&format!(r"{SPACE}*(?-u:\b)[A-Z]{{1,4}}={ANY}*$")));

static SPACES: LazyLock<Option<Regex>> = LazyLock::new(|| regex(&format!("{SPACE}+")));

/// Whitespace as `SPACE` matches it.
fn is_comment_space(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// Whether `code` holds `G<number>` as `\bG0*<number>(?![\d.])` finds it, for 20 or 21.
fn sets_code(code: &str, number: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.iter().enumerate().any(|(index, byte)| {
        if *byte != b'G'
            || index > 0 && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_')
        {
            return false;
        }
        let rest = code.get(index + 1..).unwrap_or("").trim_start_matches('0');
        rest.strip_prefix(number).is_some_and(|after| {
            !after.starts_with(|character: char| character.is_ascii_digit() || character == '.')
        })
    })
}

/// The first units a program sets: 25.4 millimetres per value in inches (G20), 1 otherwise.
fn unit_scale(lines: &[String]) -> f64 {
    let Some(comments) = COMMENTS.as_ref() else { return 1.0 };
    for line in lines {
        let code = comments.replace_all(line, "").to_uppercase();
        if sets_code(&code, "20") {
            return 25.4;
        }
        if sets_code(&code, "21") {
            return 1.0;
        }
    }
    1.0
}

/// A line as `^\s*\(\s*T(\d{1,6})\s+(.*?)\s*\)\s*$` (case-insensitive) reads it: the tool's
/// number and what the comment says of it.
fn tool_comment(line: &str) -> Option<(&str, &str)> {
    let rest =
        line.trim_start_matches(is_comment_space).strip_prefix('(')?.trim_start_matches(is_comment_space);
    let rest = rest.strip_prefix(['T', 't'])?;
    let digits = rest.len() - rest.trim_start_matches(|character: char| character.is_ascii_digit()).len();
    if !(1..=6).contains(&digits) {
        return None;
    }
    let (number, rest) = rest.split_at(digits);
    let text = rest.trim_start_matches(is_comment_space);
    if text.len() == rest.len() {
        return None;
    }
    let text = text.trim_end_matches(is_comment_space).strip_suffix(')')?.trim_end_matches(is_comment_space);
    if text.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((number, text))
}

/// The tools a program describes in comments as Autodesk Fusion's posts write them, each first time:
/// "(T1  Spiral O Metal 3.175*12mm  Makera  D=3.175 SD=3.175 FL=12. - ZMIN=-5.325 - flat end
/// mill)". The name comes before the dimensions, the diameter is D and the flute length FL, in
/// the program's units, and the kind ends the comment.
pub fn comment_tools(lines: &[String]) -> ProgramTools {
    let mut tools = ProgramTools::new();
    let (Some(fusion_kinds), Some(part_break), Some(field), Some(dimensions), Some(spaces)) =
        (FUSION_KINDS.as_ref(), PART_BREAK.as_ref(), FIELD.as_ref(), DIMENSIONS.as_ref(), SPACES.as_ref())
    else {
        return tools;
    };
    let scale = unit_scale(lines);
    for line in lines {
        let Some((number, text)) = tool_comment(line) else { continue };
        if utf16_length(line) > 400 {
            continue;
        }
        let number = parse_number(number) as i64;
        if tools.contains_key(&number) {
            continue;
        }
        let parts: Vec<&str> = part_break.split(text).collect();
        let first = parts.first().copied().unwrap_or("");
        let last = if parts.len() > 1 { parts.last().copied().unwrap_or("") } else { "" };
        let kind = (!last.contains('=') && fusion_kinds.is_match(last)).then_some(last);
        let fields: HashMap<&str, f64> = field
            .captures_iter(first)
            .filter_map(|found| Some((found.get(1)?.as_str(), parse_number(found.get(2)?.as_str()))))
            .collect();
        let measure = |key: &str| fields.get(key).filter(|value| **value > 0.0).map(|value| value * scale);
        let described = dimensions.replace(first, "");
        // Fusion's posts write "<description>  <vendor>  <product ID>", two spaces apart, an
        // empty one left empty: read by position, a vendor left out keeps the product ID after
        // it. The dimensions take the spaces before them, so a product ID left out leaves two
        // columns. Any other number of columns is a description of its own.
        let columns: Vec<&str> = described.split("  ").map(trim_space).collect();
        let present = |column: &&str| !column.is_empty();
        let (name, vendor, product_id) = match columns.as_slice() {
            [name, vendor, product] => {
                ((*name).to_owned(), Some(*vendor).filter(present), Some(*product).filter(present))
            }
            [name, vendor] => ((*name).to_owned(), Some(*vendor).filter(present), None),
            _ => (described.to_string(), None, None),
        };
        let name = spaces.replace_all(&name, " ");
        let name = trim_space(&name);
        let tool = ProgramTool {
            number,
            name: (!name.is_empty()).then(|| name.to_owned()),
            diameter: measure("D"),
            flute_length: measure("FL"),
            kind: kind.map(str::to_lowercase),
            product_id: product_id.map(str::to_owned),
            vendor: vendor.map(str::to_owned),
        };
        if tool.diameter.is_some() || tool.kind.is_some() {
            tools.insert(number, tool);
        }
    }
    tools
}

/// What a program says of its tools: what its CAM's markers describe (`CamMarkers::tools`), else
/// its comments as Autodesk Fusion's posts write them.
pub fn program_tools(text: &str, markers: Option<&CamMarkers>) -> ProgramTools {
    let lines = source_lines(text);
    markers
        .and_then(|markers| markers.tools)
        .and_then(|tools| tools(&lines))
        .unwrap_or_else(|| comment_tools(&lines))
}
