//! What a generated PCB program shows in its operation's editor: the tool
//! slots it selects, and the converter's warnings worth showing.

use std::sync::LazyLock;

use regex::Regex;

use openspindle_nc::numbers::{number_text, parse_number, trim_space};

/// A program's words, comments first so tool references in them do not count. The letter class
/// is spelled out: JS's `/i` without `u` does not fold non-ASCII letters into `a-z`.
static WORDS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"\([^)]*\)|;[^\r\n]*|([a-zA-Z])\s*([+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+))").ok()
});

/// Distinct tool numbers a program selects; words in comments do not count.
pub fn generated_tool_slots(source: &str) -> Vec<String> {
    let Some(words) = WORDS.as_ref() else { return vec![] };
    let mut slots: Vec<f64> = vec![];
    for captures in words.captures_iter(source) {
        let is_tool = captures.get(1).is_some_and(|letter| letter.as_str().eq_ignore_ascii_case("t"));
        if let (true, Some(value)) = (is_tool, captures.get(2)) {
            let slot = parse_number(value.as_str());
            if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
    }
    slots.sort_by(f64::total_cmp);
    slots.into_iter().map(number_text).collect()
}

pub fn multiple_tools_message(slots: &[String], role: &str) -> String {
    let tools: Vec<String> = slots.iter().map(|slot| format!("T{slot}")).collect();
    let hint = if role == "drill" { " Choose Mill Drill to make every hole with one end mill." } else { "" };
    format!(
        "This file generates multiple tool slots ({}). PCB operations support one tool.{hint}",
        tools.join(", ")
    )
}

/// Generic notices every generation repeats; the editor does not show them.
const GENERIC_WARNINGS: [&str; 2] = [
    "Machining values are examples, not a verified tool/material recipe. Confirm the work offset, tooling, clearances and depth before Run.",
    "SVGs show pcb2gcode geometry before back-side mirroring. OpenSpindle previews the actual generated CNC coordinates.",
];

const BOARD_DIMENSIONS_UNKNOWN: &str =
    "Warning: Board dimensions unknown. Gcode for drilling will be probably misaligned.";

/// The operation a warning is for: its input's role, its drill side and whether it starts at
/// zero, as its values hold them (`None` when not a string or boolean there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarningContext<'a> {
    pub role: &'a str,
    pub drill_side: Option<&'a str>,
    pub zero_start: Option<bool>,
}

/// The warnings worth showing for one generated operation.
pub fn operation_warnings(warnings: &[String], context: WarningContext<'_>) -> Vec<String> {
    // pcb2gcode says this for every drill-only input. Front drilling with zero-start disabled
    // and no tiling preserves the exported coordinates.
    let preserved =
        context.role == "drill" && context.drill_side == Some("front") && context.zero_start == Some(false);
    warnings
        .iter()
        .filter(|warning| !GENERIC_WARNINGS.contains(&warning.as_str()))
        .map(|warning| {
            if preserved {
                // JS `replace` with a string pattern replaces the first occurrence only.
                trim_space(&warning.replacen(BOARD_DIMENSIONS_UNKNOWN, "", 1)).to_owned()
            } else {
                warning.clone()
            }
        })
        .filter(|warning| !warning.is_empty())
        .collect()
}
