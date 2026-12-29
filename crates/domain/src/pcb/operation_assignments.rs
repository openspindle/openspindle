//! Which library tools a generated PCB operation runs with.

use indexmap::IndexMap;
use openspindle_nc::block::is_space;
use serde_json::Value;

use super::operation_data::PCBOperationData;
use super::operation_settings::{GEOMETRY_FIELDS, drill_method, tool_fields};
use crate::operations::operation::Operation;
use crate::setup::setup::Setup;
use openspindle_nc::numbers::{number_text, parse_number, trim_space};

/// Library tool ids by local NC slot ("default" for an unnumbered binding), in the order a JS
/// object keeps its keys: slot numbers ascending, then "default".
pub type ToolAssignments = IndexMap<String, String>;

/// JS line terminators, which `.` does not match.
fn is_line_terminator(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// A line without its `;` comment (`/;.*$/`: the first `;` with no line terminator after it)
/// and its `(…)` comments (`/\([^)]*\)/g`).
fn code_of(line: &str) -> String {
    let tail = line.rfind(is_line_terminator).map_or(0, |index| index + 1);
    let line = match line[tail..].find(';') {
        Some(index) => &line[..tail + index],
        None => line,
    };
    let mut code = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')') else { break };
        code.push_str(&rest[..open]);
        rest = &rest[open + close + 1..];
    }
    code.push_str(rest);
    code
}

/// The tool numbers a line of code selects: `/(?:^|\s)T\s*(\d+)(?=\s|$)/gi`.
fn line_slots(code: &str, slots: &mut Vec<String>) {
    let characters: Vec<char> = code.chars().collect();
    for (index, character) in characters.iter().enumerate() {
        if !character.eq_ignore_ascii_case(&'t') || (index > 0 && !is_space(characters[index - 1])) {
            continue;
        }
        let mut at = index + 1;
        while characters.get(at).copied().is_some_and(is_space) {
            at += 1;
        }
        let digits = at;
        while characters.get(at).is_some_and(char::is_ascii_digit) {
            at += 1;
        }
        if at > digits && characters.get(at).is_none_or(|next| is_space(*next)) {
            let digits: String = characters[digits..at].iter().collect();
            let slot = number_text(parse_number(&digits));
            if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
    }
}

/// The library tools the workspace assigned to the tool numbers a program selects.
fn assigned_source_tools(source: &str, assignments: &ToolAssignments) -> Vec<String> {
    let mut slots = vec![];
    // `split(/\r?\n/)`: a lone carriage return stays in its line.
    for line in source.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line_slots(&code_of(line), &mut slots);
    }
    let default = || assignments.get("default").cloned().unwrap_or_default();
    if slots.is_empty() {
        return vec![default()];
    }
    slots.iter().map(|slot| assignments.get(slot).cloned().unwrap_or_else(default)).collect()
}

/// A value of the operation as a number it keeps: a string that reads as a finite number.
fn previous_number(data: &PCBOperationData, key: &str) -> Option<String> {
    let value = data
        .values
        .get(key)
        .filter(|value| !value.is_null())
        .or_else(|| data.generated_values.as_ref().and_then(|values| values.get(key)))?;
    let Value::String(text) = value else { return None };
    (!trim_space(text).is_empty() && parse_number(text).is_finite()).then(|| text.clone())
}

/// Workspace tool assignments are authoritative for a generated operation. When they name
/// another tool, the operation follows it without silently choosing a cutting preset: its
/// cutting values stay as explicit edits, while the tool's geometry supplies the diameter.
/// None when nothing changes.
pub fn sync_operation_assignments(
    data: &PCBOperationData,
    source: &str,
    assignments: &ToolAssignments,
) -> Option<PCBOperationData> {
    let assigned_ids: Vec<String> =
        assigned_source_tools(source, assignments).into_iter().filter(|id| !id.is_empty()).collect();
    let assigned = if assigned_ids.contains(&data.tool_id) {
        data.tool_id.clone()
    } else {
        assigned_ids.first().cloned().unwrap_or_default()
    };
    if assigned == data.tool_id {
        return None;
    }
    let mut next = PCBOperationData { tool_id: assigned, preset_id: String::new(), ..data.clone() };
    for key in tool_fields(Some(&data.file.role), drill_method(data)) {
        if GEOMETRY_FIELDS.contains(&key.as_str()) {
            next.values.shift_remove(&key);
        } else if !next.values.contains_key(&key)
            && let Some(value) = previous_number(data, &key)
        {
            next.values.insert(key, Value::String(value));
        }
    }
    Some(next)
}

/// Which library tool each local NC slot currently runs with.
pub fn tool_assignments(plate: &Setup, operation: &Operation) -> ToolAssignments {
    let mut assignments = ToolAssignments::new();
    for binding in &operation.tools {
        let tool_id = plate
            .tools
            .iter()
            .find(|tool| tool.number == binding.setup)
            .and_then(|tool| tool.tool_id.clone());
        if let Some(tool_id) = tool_id.filter(|id| !id.is_empty()) {
            let key = binding.local.map_or_else(|| "default".to_owned(), |local| local.to_string());
            assignments.insert(key, tool_id);
        }
    }
    // A JS object lists integer keys first, ascending, then the others as they came.
    let index = |key: &String| key.parse::<u32>().ok().filter(|number| number.to_string() == *key);
    assignments.sort_by(|a, _, b, _| match (index(a), index(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    assignments
}
