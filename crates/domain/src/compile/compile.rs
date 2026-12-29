//! Compiling a setup: its operations' NC, combined into the one program the setup
//! runs, with each operation's lines, the program's sections and pause points, and what keeps an
//! operation out of it.
//!
//! The caches each setup's result by its object (and the parsed program by its operations
//! array); here every call compiles, and callers keep the results they reuse.

use std::collections::{HashMap, HashSet};

use openspindle_machine_contract::assists::AssistMode;
use openspindle_machine_contract::primitives::utf8_byte_length;
use serde::{Deserialize, Serialize};

use super::generation::{Unplannable, refusal_diagnostics};
use super::nc_unit::{UnitLine, read_nc_unit};
use super::sections::{ProgramSection, SectionKind, SectionMachine, SectionRange, build_program_sections};
use crate::diagnostics::{Diagnostic, diagnostic_operation};
use crate::machines::catalog::definition_for_setup;
use crate::machines::definition::MachineDefinition;
use crate::operations::kinds::{ResolveContext, ResolvedNc, kind_of, resolve_operation};
use crate::operations::operation::{OPERATION_LIMITS, Operation};
use crate::setup::active::active_setup;
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;
use openspindle_nc::codes::is_program_end;
use openspindle_nc::gcode::{GCodeProgram, MAX_PROGRAM_LINES, parse_gcode, source_lines};
use openspindle_rules::RuleLines;

/// An exported program imports again as one NC operation, so it shares that limit.
const MAX_BYTES: usize = OPERATION_LIMITS.nc_bytes;

/// An operation's lines in the compiled program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationSpan {
    pub operation_id: String,
    /// Inclusive 1-based lines of the compiled program, including the operation header.
    pub start_line: usize,
    pub end_line: usize,
    /// Line of the operation's own first NC line (after the header).
    pub body_start_line: usize,
}

/// A section of a compiled setup's program, of one of its operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledSection {
    #[serde(flatten)]
    pub section: ProgramSection,
    /// `{operation_id}/{key}`: stable across edits of other operations.
    pub id: String,
    pub operation_id: String,
}

/// Why a compiled program pauses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PauseReason {
    /// The operation's Stop before.
    StopBefore,
    /// A height map review.
    Review,
    /// M0/M1 in the NC.
    Program,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PausePoint {
    pub line: usize,
    pub operation_id: String,
    pub reason: PauseReason,
}

/// How a setup's program was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CompileMode {
    /// No operation resolved.
    Empty,
    /// One operation emitted byte-for-byte.
    Verbatim,
    /// Operations combined with headers.
    Compose,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledSetup {
    pub mode: CompileMode,
    pub program: GCodeProgram,
    pub spans: Vec<OperationSpan>,
    pub sections: Vec<CompiledSection>,
    pub pause_points: Vec<PausePoint>,
    pub diagnostics: Vec<Diagnostic>,
}

struct Resolved<'a> {
    operation: &'a Operation,
    nc: ResolvedNc,
}

fn identity(operation: &Operation) -> bool {
    operation.tools.iter().all(|binding| binding.local == binding.setup)
}

/// An operation's numbered bindings: its own T number, and the table number it runs as.
fn numbered_bindings(operation: &Operation) -> Vec<(i64, i64)> {
    operation.tools.iter().filter_map(|binding| Some((binding.local?, binding.setup?))).collect()
}

/// A T word's value as a tool number; None for one that is not a whole number.
fn tool_number(value: f64) -> Option<i64> {
    (value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0).then_some(value as i64)
}

/// T words rewritten through the operation's bindings; end words and `%` removed.
fn rewrite(line: &UnitLine, tool_map: &HashMap<i64, i64>) -> String {
    let mut edits: Vec<(usize, usize, String)> = vec![];
    if let Some(delimiter) = line.delimiter {
        edits.push((delimiter, delimiter + 1, String::new()));
    }
    // "N100 M30" must not leave a bare "N100" block behind.
    let end_only = line.words.iter().any(is_program_end)
        && line.words.iter().all(|word| is_program_end(word) || word.letter == 'N');
    for word in &line.words {
        if is_program_end(word) || (end_only && word.letter == 'N') {
            edits.push((word.start, word.end, String::new()));
        } else if word.letter == 'T'
            && let Some(&target) = tool_number(word.value).and_then(|number| tool_map.get(&number))
            && target as f64 != word.value
        {
            edits.push((word.start, word.end, format!("T{target}")));
        }
    }
    if edits.is_empty() {
        return line.original.clone();
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    let mut rewritten = line.original.clone();
    for (start, end, replacement) in edits {
        let end = end.min(rewritten.len());
        let start = start.min(end);
        if rewritten.is_char_boundary(start) && rewritten.is_char_boundary(end) {
            rewritten.replace_range(start..end, &replacement);
        }
    }
    rewritten
}

/// What comes before every operation and before the program's end: the modes the NC assumes,
/// the tool retracted to the machine's clearance, then the spindle and coolant stopped, as the
/// end words removed from the operation before would stop them. A tool left in the cut rises
/// out of it still turning. The modes come first, as the retract is in millimetres.
fn boundary(kit: &MachineDefinition) -> [String; 3] {
    ["G21 G90 G17 G94".to_owned(), kit.clearance_retract.clone(), "M5 M9".to_owned()]
}

/// Where a program starts: a job's at the machine's clearance, its first operation after the
/// retract every operation starts with (`boundary`); an interactive run's where the user brought
/// the probe, its operation starting there without the retract, as its routine touches from where
/// the probe is (a pocket's walls at the height it starts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramStart {
    Clearance,
    WhereTheToolIs,
}

/// What comes before an operation: `boundary`, without the retract for the first operation of a
/// program that starts where the tool is.
fn opening(kit: &MachineDefinition, start: ProgramStart, first: bool) -> Vec<String> {
    match (start, first) {
        (ProgramStart::WhereTheToolIs, true) => vec!["G21 G90 G17 G94".to_owned(), "M5 M9".to_owned()],
        _ => boundary(kit).to_vec(),
    }
}

/// Whether `line` only switches the machine's vacuum (`MachineDefinition::switches_vacuum`): the
/// switch, its power (S) and its block number.
fn only_switches_vacuum(line: &UnitLine, kit: &MachineDefinition) -> bool {
    kit.switches_vacuum(&line.words).is_some()
        && line.words.iter().all(|word| matches!(word.letter, 'N' | 'M' | 'S'))
        && line.words.iter().filter(|word| word.letter == 'M').count() == 1
}

/// An operation's line as the setup machines it: rewritten (`rewrite`), and with the setup's
/// Vacuum Off, a block that only switches the vacuum left as a comment, so the vacuum stays off.
fn machined(
    line: &UnitLine,
    tool_map: &HashMap<i64, i64>,
    vacuum_off: bool,
    kit: &MachineDefinition,
) -> String {
    match vacuum_off && only_switches_vacuum(line, kit) {
        true => format!("; Vacuum Off: {}", line.original.trim()),
        false => rewrite(line, tool_map),
    }
}

struct Composed {
    text: String,
    spans: Vec<OperationSpan>,
    stop_lines: Vec<(usize, String)>,
    review_lines: HashSet<usize>,
}

fn compose(
    resolved: &[Resolved<'_>],
    refusals: &mut Vec<Unplannable>,
    kit: &MachineDefinition,
    vacuum_off: bool,
    start: ProgramStart,
) -> Composed {
    let mut output: Vec<String> = vec![];
    let mut spans = vec![];
    let mut stop_lines = vec![];
    let mut review_lines = HashSet::new();
    let combined = resolved.len() > 1;
    for Resolved { operation, nc } in resolved {
        let start_line = output.len() + 1;
        output.push(format!("; Operation: {}", operation.name));
        let unit = match read_nc_unit(&nc.nc, nc.policy, combined, kit.read_nc_block) {
            Ok(unit) => unit,
            Err(problem) => {
                refusals.push(Unplannable::OperationUnsafe {
                    operation_id: operation.id.clone(),
                    line: problem.line,
                    problem: problem.message,
                });
                output.push("; Skipped: this operation cannot be combined safely.".to_owned());
                spans.push(OperationSpan {
                    operation_id: operation.id.clone(),
                    start_line,
                    end_line: output.len(),
                    body_start_line: output.len() + 1,
                });
                continue;
            }
        };
        output.extend(opening(kit, start, spans.is_empty()));
        if operation.stop_before {
            output.push("M0".to_owned());
            stop_lines.push((output.len(), operation.id.clone()));
        }
        let body_start_line = output.len() + 1;
        let tool_map: HashMap<i64, i64> = numbered_bindings(operation).into_iter().collect();
        output.extend(unit.lines.iter().map(|line| machined(line, &tool_map, vacuum_off, kit)));
        for review in &nc.review_lines {
            if let Some(line) = (body_start_line + review).checked_sub(1) {
                review_lines.insert(line);
            }
        }
        spans.push(OperationSpan {
            operation_id: operation.id.clone(),
            start_line,
            end_line: output.len(),
            body_start_line,
        });
    }
    // The program ends as every operation starts, so no job ends with the tool in the cut.
    if !resolved.is_empty() {
        output.extend(boundary(kit));
        output.push("M2".to_owned());
    }
    Composed { text: output.join("\n"), spans, stop_lines, review_lines }
}

/// The program and its sections: the sections follow from the program, the spans, the
/// operations' tool bindings and the machine.
fn parsed(
    plate: &Setup,
    text: &str,
    spans: &[OperationSpan],
    kit: &MachineDefinition,
) -> (GCodeProgram, Vec<CompiledSection>) {
    let program = parse_gcode(text, Some(&plate.name), None);
    let operations: HashMap<&str, &Operation> =
        plate.operations.iter().map(|operation| (operation.id.as_str(), operation)).collect();
    let sections = spans
        .iter()
        .flat_map(|span| {
            // Keys use the operation's own T numbers: renumbering the table keeps section ids.
            let operation = operations.get(span.operation_id.as_str());
            let own: HashMap<i64, i64> = operation
                .map(|operation| numbered_bindings(operation))
                .unwrap_or_default()
                .into_iter()
                .map(|(local, number)| (number, local))
                .collect();
            let key_tool = |tool: f64| {
                tool_number(tool).and_then(|number| own.get(&number)).map_or(tool, |&local| local as f64)
            };
            build_program_sections(
                &program,
                SectionMachine::from(kit),
                Some(SectionRange { start_line: span.body_start_line, end_line: span.end_line }),
                &key_tool,
            )
            .into_iter()
            .map(|section| CompiledSection {
                id: format!("{}/{}", span.operation_id, section.key),
                operation_id: span.operation_id.clone(),
                section,
            })
            .collect::<Vec<_>>()
        })
        .collect();
    (program, sections)
}

/// The first line of the program that cannot run as written, which the preview leaves out, of
/// its operation (on its own line) or of the program; None when every line can run.
fn unreadable_lines(plate: &Setup, program: &GCodeProgram, spans: &[OperationSpan]) -> Option<Unplannable> {
    let unreadable = program.unreadable?;
    let line = unreadable.line;
    let span = spans.iter().find(|item| line >= item.body_start_line && line <= item.end_line);
    let operation = span.and_then(|span| plate.operations.iter().find(|item| item.id == span.operation_id));
    Some(Unplannable::NcUnreadable {
        operation_id: operation.map(|operation| operation.id.clone()),
        line: span.map_or(line, |span| line - span.body_start_line + 1),
        problem: unreadable.problem,
        more: unreadable.count.saturating_sub(1),
    })
}

/// The pause points of a program's sections, and of its operations' Stop before, in line order.
fn pause_points(
    sections: &[CompiledSection],
    review_lines: &HashSet<usize>,
    stop_lines: Vec<(usize, String)>,
) -> Vec<PausePoint> {
    let mut points: Vec<PausePoint> = sections
        .iter()
        .filter(|section| section.section.kind == SectionKind::Pause)
        .map(|section| PausePoint {
            line: section.section.start_line,
            operation_id: section.operation_id.clone(),
            reason: if review_lines.contains(&section.section.start_line) {
                PauseReason::Review
            } else {
                PauseReason::Program
            },
        })
        .chain(stop_lines.into_iter().map(|(line, operation_id)| PausePoint {
            line,
            operation_id,
            reason: PauseReason::StopBefore,
        }))
        .collect();
    points.sort_by_key(|point| point.line);
    points
}

/// The program of a setup on a machine no machine definition has: none, as nothing says how its machine reads
/// NC, with why.
fn unknown_machine(plate: &Setup, name: Option<&str>) -> CompiledSetup {
    CompiledSetup {
        mode: CompileMode::Empty,
        program: parse_gcode("", name, None),
        spans: vec![],
        sections: vec![],
        pause_points: vec![],
        diagnostics: refusal_diagnostics(plate, None, &[Unplannable::MachineUnknown]),
    }
}

fn compile_machined(plate: &Setup, tools: &[Tool], start: ProgramStart) -> CompiledSetup {
    let Some(kit) = definition_for_setup(plate) else { return unknown_machine(plate, None) };
    let context = ResolveContext { definition: kit, tools };
    let mut refusals = vec![];
    let mut resolved = vec![];
    for operation in &plate.operations {
        match resolve_operation(operation, plate, &context) {
            Ok(nc) => resolved.push(Resolved { operation, nc }),
            Err(unplannable) => refusals.push(unplannable),
        }
    }
    let lone = if resolved.len() == 1 && plate.operations.len() == 1 { resolved.first() } else { None };
    // Vacuum Off keeps the vacuum off whatever the program switches.
    let vacuum_off = plate.assists.vacuum == AssistMode::Off;
    let mut mode = CompileMode::Compose;
    let mut text: String;
    let mut spans: Vec<OperationSpan>;
    let mut stop_lines = vec![];
    let mut review_lines = HashSet::new();
    match lone {
        _ if resolved.is_empty() => {
            mode = CompileMode::Empty;
            text = String::new();
            spans = vec![];
        }
        Some(lone)
            if !vacuum_off
                && kind_of(lone.operation).verbatim
                && !lone.operation.stop_before
                && identity(lone.operation) =>
        {
            // A single program is machined exactly as imported: its bytes are never rewritten.
            mode = CompileMode::Verbatim;
            text = lone.nc.nc.clone();
            spans = vec![OperationSpan {
                operation_id: lone.operation.id.clone(),
                start_line: 1,
                end_line: source_lines(&text).len(),
                body_start_line: 1,
            }];
            review_lines = lone.nc.review_lines.iter().copied().collect();
        }
        _ => {
            let composed = compose(&resolved, &mut refusals, kit, vacuum_off, start);
            text = composed.text;
            spans = composed.spans;
            stop_lines = composed.stop_lines;
            review_lines = composed.review_lines;
        }
    }
    let line_count = if text.is_empty() { 0 } else { text.bytes().filter(|byte| *byte == b'\n').count() + 1 };
    if line_count > MAX_PROGRAM_LINES || utf8_byte_length(&text) > MAX_BYTES {
        refusals.push(Unplannable::ProgramTooLarge);
        text = String::new();
        spans = vec![];
        mode = CompileMode::Empty;
    }
    let (program, sections) = parsed(plate, &text, &spans, kit);
    if let Some(unreadable) = unreadable_lines(plate, &program, &spans) {
        refusals.push(unreadable);
    }
    let pause_points = pause_points(&sections, &review_lines, stop_lines);
    let diagnostics = refusal_diagnostics(plate, Some(kit), &refusals);
    CompiledSetup { mode, program, spans, sections, pause_points, diagnostics }
}

/// Pure and total: always returns a program plus diagnostics, never fails. It compiles the setup
/// as it machines (`active_setup`), without its suppressed operations. `tools` is the library
/// the setup's table refers to. (The keeps each setup's result while the library tools its
/// table holds stay the same objects; callers here cache.)
pub fn compile_setup(plate: &Setup, tools: &[Tool]) -> CompiledSetup {
    compile_machined(&active_setup(plate), tools, ProgramStart::Clearance)
}

/// The same, for a program that starts where the tool is (`ProgramStart::WhereTheToolIs`): an
/// interactive run's.
pub fn compile_setup_where_the_tool_is(plate: &Setup, tools: &[Tool]) -> CompiledSetup {
    compile_machined(&active_setup(plate), tools, ProgramStart::WhereTheToolIs)
}

/// One operation's own NC as a program of its own, as its source is read: what it contributes,
/// with its own tool numbers and without what combining adds, sectioned and paused as a compiled
/// setup is. An operation whose NC does not resolve is an empty program with that diagnostic.
pub fn compile_operation(plate: &Setup, operation: &Operation, tools: &[Tool]) -> CompiledSetup {
    let Some(kit) = definition_for_setup(plate) else { return unknown_machine(plate, Some(&operation.name)) };
    let resolved = match resolve_operation(operation, plate, &ResolveContext { definition: kit, tools }) {
        Ok(resolved) => resolved,
        Err(unplannable) => {
            return CompiledSetup {
                mode: CompileMode::Empty,
                program: parse_gcode("", Some(&operation.name), None),
                spans: vec![],
                sections: vec![],
                pause_points: vec![],
                diagnostics: refusal_diagnostics(plate, Some(kit), &[unplannable]),
            };
        }
    };
    let program = parse_gcode(&resolved.nc, Some(&operation.name), None);
    let sections: Vec<CompiledSection> =
        build_program_sections(&program, SectionMachine::from(kit), None, &|tool| tool)
            .into_iter()
            .map(|section| CompiledSection {
                id: format!("{}/{}", operation.id, section.key),
                operation_id: operation.id.clone(),
                section,
            })
            .collect();
    let reviews: HashSet<usize> = resolved.review_lines.iter().copied().collect();
    let pause_points = sections
        .iter()
        .filter(|section| section.section.kind == SectionKind::Pause)
        .map(|section| PausePoint {
            line: section.section.start_line,
            operation_id: operation.id.clone(),
            reason: if reviews.contains(&section.section.start_line) {
                PauseReason::Review
            } else {
                PauseReason::Program
            },
        })
        .collect();
    CompiledSetup {
        mode: CompileMode::Verbatim,
        spans: vec![OperationSpan {
            operation_id: operation.id.clone(),
            start_line: 1,
            end_line: program.line_count,
            body_start_line: 1,
        }],
        program,
        sections,
        pause_points,
        diagnostics: vec![],
    }
}

/// The lines of the compiled program a diagnostic concerns, for a program listing to mark: the
/// program lines it names (`lines`), else its one line (`line`), which is in the compiled
/// program for a setup's diagnostic and in its operation's body for an operation's. Empty when
/// it names none, or its line is not in the program (an operation's body that was skipped).
pub fn program_lines_of(compiled: &CompiledSetup, diagnostic: &Diagnostic) -> Vec<RuleLines> {
    if let Some(lines) = diagnostic.lines.as_ref().filter(|lines| !lines.is_empty()) {
        return lines.clone();
    }
    let Some(line) = diagnostic.line.filter(|line| *line >= 1) else { return vec![] };
    let program = match diagnostic_operation(diagnostic) {
        None => Some(line),
        Some(operation) => {
            compiled.spans.iter().find(|span| span.operation_id == operation).and_then(|span| {
                let program = line + span.body_start_line as u64 - 1;
                (span.body_start_line as u64..=span.end_line as u64).contains(&program).then_some(program)
            })
        }
    };
    program
        .filter(|program| *program <= compiled.program.line_count as u64)
        .map(|program| vec![RuleLines { start: program, end: program }])
        .unwrap_or_default()
}
