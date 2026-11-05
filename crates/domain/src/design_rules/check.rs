//! The design rule check: a setup's compiled program against the move
//! rules and its machine's program rules, with where each breaks.

use std::collections::HashMap;
use std::sync::Arc;

use openspindle_nc::block::read_nc_block;
use openspindle_rules::{RuleLines, RuleResult, RuleRun, RuleSettings, RuleSeverity, RuleStage, run_rules};
use serde::{Deserialize, Serialize};

use super::move_rules::{EPSILON, max_depth_under_stock};
use super::program_rules::{FRESH_START, ProgramStart, finding_lines, program_end, suggestion};
use crate::compile::compile::{CompileMode, CompiledSetup};
use crate::compile::sections::machine_retract;
use crate::diagnostics::{
    Diagnostic, DiagnosticDetails, Place, QuickFix, SETUP_SUBJECT, Severity, diagnostic_operation, error,
    operation_subject, warning,
};
use crate::geometry::rotation::round_nm;
use crate::machines::catalog::definition_for_setup;
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{NodeRef, Problem, Resolved};
use crate::operations::kept_nc::kept_nc_context;
use crate::operations::kinds::kind_of;
use crate::operations::operation::{Operation, OperationSource};
use crate::operations::toolpath_parts::own_line;
use crate::primitives::{capitalize, tool_number_text};
use crate::rules::rules::rules_of;
use crate::rules::stages::{
    Descent, MoveStage, MoveSubject, MoveTool, ProgramStage, ToolDiameterStage, ToolLengthStage,
    ToolMoveSubject, program_subject,
};
use crate::setup::composition::work_origin;
use crate::setup::setup::Setup;
use crate::tools::tool::Tool;
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::gcode::{GCodeSegment, Point3};
use openspindle_nc::numbers::{grouped_decimal, hypot, nan_max, nan_min};
use openspindle_nc::program_lines::{lines_text, program_lines};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignRuleCheck {
    /// What the setup breaks of the rules, each a diagnostic coded by its rule's id, with the
    /// lines of the compiled program it is on and what resolves it as its advice: errors first,
    /// then by operation and rule.
    pub violations: Vec<Diagnostic>,
    /// What was not checked, and why.
    pub notes: Vec<String>,
}

/// What a violation suggests where its rule offers no change and gives no advice.
const IGNORE: &str = "Ignore";

/// How far above the stock top a tool at the machine's clearance is taken to be.
const CLEARANCE: f64 = 1e6;
/// Violations are shown by at most this many ranges of lines each.
const SHOWN_RANGES: usize = 200;

/// Where the setup is cut, in the program's coordinates (from the work origin): the stock's box,
/// or without stock, below Z0 over the extent of the cutting moves.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Region {
    min: [f64; 2],
    max: [f64; 2],
    top: f64,
    /// The stock's bottom; None without stock.
    bottom: Option<f64>,
}

/// A segment's tool as a table number: None for one that is not a whole number.
fn tool_number(tool: f64) -> Option<i64> {
    (tool.fract() == 0.0).then_some(tool as i64)
}

/// Feed moves cut, except those of the machine's probes (`numbers`).
fn cutting(numbers: &ToolNumbers, segment: &GCodeSegment) -> bool {
    !segment.rapid && !numbers.is_probe(tool_number(segment.tool))
}

/// Where the setup is cut, as the setup's assembly places its stock and its work origin; what
/// it could not place, as a problem.
fn stock_region(
    numbers: &ToolNumbers,
    plate: &Setup,
    (resolved, table): (&Resolved, &NodeRef),
    segments: &[GCodeSegment],
) -> Result<Option<Region>, Problem> {
    if plate.stock().is_some() {
        let (stock, origin) = (resolved.bounds_in(&resolved.stock()?, table)?, work_origin(resolved, table)?);
        // To the nanometre, as positions are kept: what resolving adds below that is noise.
        let [x, y, z] = [0, 1, 2].map(|axis| round_nm(stock.min[axis] - origin[axis]));
        let size = stock.size().map(round_nm);
        return Ok(Some(Region {
            min: [x, y],
            max: [x + size[0], y + size[1]],
            top: z + size[2],
            bottom: Some(z),
        }));
    }
    let mut min = [f64::INFINITY, f64::INFINITY];
    let mut max = [f64::NEG_INFINITY, f64::NEG_INFINITY];
    for segment in segments.iter().filter(|segment| cutting(numbers, segment)) {
        for point in [segment.start, segment.end] {
            for axis in 0..2 {
                // NaN wins.
                min[axis] = nan_min(min[axis], point[axis]);
                max[axis] = nan_max(max[axis], point[axis]);
            }
        }
    }
    Ok((min[0] <= max[0]).then_some(Region { min, max, top: 0.0, bottom: None }))
}

/// What the setup's tools give by their table numbers, the program's tool under None, as a Map
/// keeps them (a later entry for a number replaces an earlier); an entry whose library tool
/// gives nothing is left out.
struct ByToolNumber<T>(Vec<(Option<i64>, T)>);

impl<T> ByToolNumber<T> {
    fn of(plate: &Setup, library: &[Tool], value: impl Fn(Option<i64>, &Tool) -> Option<T>) -> Self {
        let mut values: Vec<(Option<i64>, T)> = vec![];
        for entry in &plate.tools {
            let tool = library.iter().find(|item| Some(&item.id) == entry.tool_id.as_ref());
            let Some(value) = tool.and_then(|tool| value(entry.number, tool)) else {
                continue;
            };
            match values.iter_mut().find(|(number, _)| *number == entry.number) {
                Some(entry) => entry.1 = value,
                None => values.push((entry.number, value)),
            }
        }
        Self(values)
    }

    fn get(&self, number: Option<i64>) -> Option<&T> {
        self.0.iter().find(|(key, _)| *key == number).map(|(_, value)| value)
    }

    /// What a segment's tool gives: its number's, else the program's tool's.
    fn of_segment(&self, tool: f64) -> Option<&T> {
        // A Map holds no number that is not a whole one, and null only under null.
        let own = tool_number(tool).and_then(|number| self.get(Some(number)));
        own.or_else(|| self.get(None))
    }
}

/// The setup's tools as the move rules need them: their ends, and their lengths.
struct SetupTools {
    ends: ByToolNumber<ToolEnd>,
    tools: ByToolNumber<Arc<MoveTool>>,
}

/// A length a tool gives: a positive number.
fn length(value: Option<f64>) -> Option<f64> {
    value.filter(|value| *value > 0.0)
}

/// A library tool's lengths as the tool length rules test them.
fn move_tool(number: Option<i64>, tool: &Tool) -> MoveTool {
    let geometry = &tool.geometry;
    let flute_length = length(geometry.flute_length);
    // A neck narrower than the cut clears the wall up to the shoulder.
    let narrow = length(geometry.shoulder_diameter)
        .zip(length(tool.diameter))
        .is_some_and(|(neck, diameter)| neck < diameter - EPSILON);
    let neck_length = length(geometry.shoulder_length)
        .filter(|shoulder| narrow && flute_length.is_some_and(|flutes| *shoulder > flutes));
    MoveTool {
        number,
        name: tool.name.clone(),
        flute_length,
        neck_length,
        body_length: length(geometry.body_length),
    }
}

/// A tool's end as it cuts: its radius, and the corner radius its end rounds off with (its radius
/// for a ball end mill, 0 for a flat end mill).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ToolEnd {
    radius: f64,
    corner: f64,
}

impl ToolEnd {
    /// A library tool's end; None for a tool without a diameter.
    fn of(tool: &Tool) -> Option<Self> {
        let radius = tool.diameter.filter(|d| *d != 0.0 && !d.is_nan())? / 2.0;
        let corner = length(tool.geometry.corner_radius).map_or(0.0, |corner| corner.min(radius.abs()));
        Some(Self { radius, corner })
    }

    /// How far above its tip the end is at a distance from its axis; None past its radius.
    fn rise(&self, distance: f64) -> Option<f64> {
        if distance > self.radius + EPSILON {
            return None;
        }
        let round = (distance - (self.radius - self.corner)).clamp(0.0, self.corner);
        Some(self.corner - (self.corner * self.corner - round * round).max(0.0).sqrt())
    }
}

impl SetupTools {
    fn of(plate: &Setup, library: &[Tool]) -> Self {
        Self {
            ends: ByToolNumber::of(plate, library, |_, tool| ToolEnd::of(tool)),
            tools: ByToolNumber::of(plate, library, |number, tool| Some(Arc::new(move_tool(number, tool)))),
        }
    }

    /// A segment's tool's end: its number's, else the program's tool's; None when neither has a
    /// diameter.
    fn end(&self, tool: f64) -> Option<ToolEnd> {
        self.ends.of_segment(tool).copied()
    }

    /// The widest radius of the setup's tools; None when none has a diameter.
    fn widest(&self) -> Option<f64> {
        self.ends.0.iter().map(|(_, end)| end.radius.abs()).reduce(f64::max)
    }
}

/// A cutting move as what it removes: its path and its tool's end.
struct Cut {
    start: Point3,
    end: Point3,
    tool: ToolEnd,
}

impl Cut {
    /// How deep it cut at a point: how low its tool's end reaches over the point where its path
    /// comes nearest; None where its tool does not pass over the point.
    fn depth_at(&self, x: f64, y: f64) -> Option<f64> {
        let ([ax, ay, az], [bx, by, bz]) = (self.start, self.end);
        let (dx, dy) = (bx - ax, by - ay);
        let travel = dx * dx + dy * dy;
        // Straight down or up, it cuts as deep as its lower end.
        if travel < EPSILON * EPSILON {
            return self.tool.rise(hypot(&[x - ax, y - ay])).map(|rise| az.min(bz) + rise);
        }
        let t = (((x - ax) * dx + (y - ay) * dy) / travel).clamp(0.0, 1.0);
        let rise = self.tool.rise(hypot(&[ax + dx * t - x, ay + dy * t - y]))?;
        Some(az + (bz - az) * t + rise)
    }
}

/// The cutting moves so far, by the squares of the setup's widest tool radius their tools pass
/// over, to find those over a point.
struct Cuts {
    size: f64,
    cuts: Vec<Cut>,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Cuts {
    fn new(size: f64) -> Self {
        Self { size, cuts: vec![], cells: HashMap::new() }
    }

    fn cell(&self, value: f64) -> i64 {
        (value / self.size).floor() as i64
    }

    /// Adds a cut under every square its tool passes over: column by column, the rows its path
    /// crosses there, widened by its tool's radius.
    fn add(&mut self, cut: Cut) {
        let reach = cut.tool.radius.abs() + EPSILON;
        let ([ax, ay, _], [bx, by, _]) = (cut.start, cut.end);
        let (dx, dy) = (bx - ax, by - ay);
        let index = self.cuts.len();
        for column in self.cell(ax.min(bx) - reach)..=self.cell(ax.max(bx) + reach) {
            let low = column as f64 * self.size - reach;
            let high = (column + 1) as f64 * self.size + reach;
            // Along its path, the stretch over the column.
            let (from, to) = if dx == 0.0 {
                (0.0, 1.0)
            } else {
                let (enter, leave) = ((low - ax) / dx, (high - ax) / dx);
                (enter.min(leave).max(0.0), enter.max(leave).min(1.0))
            };
            let (y0, y1) = (ay + dy * from, ay + dy * to);
            for row in self.cell(y0.min(y1) - reach)..=self.cell(y0.max(y1) + reach) {
                self.cells.entry((column, row)).or_default().push(index);
            }
        }
        self.cuts.push(cut);
    }

    /// How deep the cuts so far reach at a point; None where none passes over it.
    fn deepest(&self, x: f64, y: f64) -> Option<f64> {
        let indices = self.cells.get(&(self.cell(x), self.cell(y)))?;
        indices.iter().filter_map(|index| self.cuts[*index].depth_at(x, y)).reduce(f64::min)
    }
}

/// Lines that move Z alone in machine coordinates (`G53 G0 Z…`): lifts to the machine's
/// clearance, which the program's work coordinates cannot follow.
fn lift_lines(lines: &[String]) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains("53") && machine_retract(&read_nc_block(line)))
        .map(|(index, _)| index + 1)
        .collect()
}

/// The lowest the part of a move over the region's footprint, widened by `margin`, reaches;
/// None when the move is not over it.
fn lowest_over(start: Point3, end: Point3, region: &Region, margin: f64) -> Option<f64> {
    let mut from = 0.0f64;
    let mut to = 1.0f64;
    for axis in 0..2 {
        let low = region.min[axis] - margin;
        let high = region.max[axis] + margin;
        let delta = end[axis] - start[axis];
        if delta.abs() < 1e-12 {
            if start[axis] < low || start[axis] > high {
                return None;
            }
            continue;
        }
        let enter = (low - start[axis]) / delta;
        let leave = (high - start[axis]) / delta;
        from = nan_max(from, nan_min(enter, leave));
        to = nan_min(to, nan_max(enter, leave));
        if from > to {
            return None;
        }
    }
    let z = |t: f64| start[2] + (end[2] - start[2]) * t;
    Some(nan_min(z(from), z(to)))
}

/// The moves of a setup's compiled program that reach below the region's top over its footprint,
/// widened by the tool's radius where its side reaches, as the move rules test them. Moves
/// straight up (retracts) leave through what the tool has cut, and a move straight down where the
/// cutting moves before it reach at least as deep at its axis cuts nothing. After a lift to the
/// machine's clearance and at the start, the tool travels above everything until a move sets Z.
///
/// Every move it reaches comes back apart too, with whether its tool has a diameter: a move
/// without one cannot be tested.
fn move_subjects(
    numbers: &ToolNumbers,
    compiled: &CompiledSetup,
    region: &Region,
    tools: &SetupTools,
) -> (Vec<MoveSubject>, Vec<ToolMoveSubject>) {
    let spans = &compiled.spans;
    let mut span_index = 0;
    let mut operation_at = |line: usize| {
        while span_index < spans.len() && spans[span_index].end_line < line {
            span_index += 1;
        }
        spans.get(span_index).filter(|span| span.start_line <= line).map(|span| span.operation_id.clone())
    };
    let lifts = lift_lines(&compiled.program.lines);
    let mut lift_index = 0;
    // Where the program starts is the preview's assumption, not a position it moves to: like a
    // lift, it leaves the tool above everything until a move sets Z.
    let mut lifted = true;
    let mut subjects = vec![];
    let mut reached = vec![];
    // Without a tool diameter nothing is cut, and the squares do not matter.
    let mut cuts = Cuts::new(tools.widest().unwrap_or(f64::INFINITY));
    for segment in &compiled.program.segments {
        while lift_index < lifts.len() && lifts[lift_index] < segment.line {
            lifted = true;
            lift_index += 1;
        }
        let [x0, y0, mut z0] = segment.start;
        let [x1, y1, z1] = segment.end;
        if lifted {
            // Moves that keep Z travel at the clearance; the first that sets it comes down from
            // there.
            if (z1 - z0).abs() < EPSILON {
                continue;
            }
            lifted = false;
            z0 = region.top + CLEARANCE;
        }
        let travel = hypot(&[x1 - x0, y1 - y0]);
        // Straight up leaves through what the tool has cut: a retract cuts nothing.
        if travel < EPSILON && z1 > z0 {
            continue;
        }
        let end = tools.end(segment.tool);
        reached.push(ToolMoveSubject {
            line: segment.line,
            operation_id: operation_at(segment.line),
            diameter: end.is_some(),
        });
        let Some(end) = end else { continue };
        let Some(lowest) = lowest_over([x0, y0, z0], segment.end, region, end.radius) else {
            continue;
        };
        // `lowest >= top - EPSILON` is false for NaN, which the goes on with.
        if lowest >= region.top - EPSILON {
            continue;
        }
        let descent = descent(&cuts, [x0, y0, z0], segment.end);
        let cutting = cutting(numbers, segment) && descent != Descent::IntoCut;
        if cutting {
            cuts.add(Cut { start: [x0, y0, z0], end: segment.end, tool: end });
        }
        subjects.push(MoveSubject {
            segment: segment.clone(),
            operation_id: operation_at(segment.line),
            cutting,
            descent,
            depth: region.top - lowest,
            under: region.bottom.map(|bottom| bottom - lowest),
            tool: tools.tools.of_segment(segment.tool).cloned(),
        });
    }
    (subjects, reached)
}

/// Whether a move from `start` to `end` goes straight down (Z falls with no travel in X or Y),
/// into what the cuts before it reach at least as deep at its axis or into the stock.
fn descent(cuts: &Cuts, start: Point3, end: Point3) -> Descent {
    let [x, y, z] = end;
    if hypot(&[x - start[0], y - start[1]]) >= EPSILON || z >= start[2] {
        return Descent::None;
    }
    match cuts.deepest(x, y) {
        Some(depth) if depth <= z + EPSILON => Descent::IntoCut,
        _ => Descent::Plunge,
    }
}

/// A tool diameter rule's failure as a violation: about its operation (the setup, for the
/// program's own lines), named by its first line in the operation's own NC.
fn diameter_violation(
    kit: &MachineDefinition,
    plate: &Setup,
    compiled: &CompiledSetup,
    result: &RuleResult<'_, '_, ToolDiameterStage>,
) -> Diagnostic {
    let finding = result.finding();
    let failure = &result.failure;
    let operation_id = failure.first.operation_id.as_deref();
    let operation = operation_id.and_then(|id| plate.operations.iter().find(|item| item.id == id));
    let span = operation_id.and_then(|id| compiled.spans.iter().rev().find(|span| span.operation_id == id));
    let line = failure.first.line;
    let first = match (span, operation) {
        (Some(span), Some(operation)) => {
            let resolved = (line as i64 - span.body_start_line as i64 + 1).max(0) as usize;
            own_line(operation, &kit.tool_numbers, resolved)
        }
        _ => line,
    };
    let subject = operation.map_or("The program", |operation| operation.name.as_str());
    let message =
        format!("{subject} {}. {}", finding.text.problem, place_text(finding.count, "first", first));
    error(
        finding.rule,
        message,
        DiagnosticDetails {
            advice: finding.text.advice,
            line: Some(first as u64),
            lines: Some(coarsen(&finding.lines, SHOWN_RANGES)),
            ..DiagnosticDetails::about(
                operation.map_or(SETUP_SUBJECT, |operation| operation_subject(&operation.id)),
            )
        },
    )
}

/// Ranges merged across their smallest gaps until at most `limit` remain.
fn coarsen(ranges: &[RuleLines], limit: usize) -> Vec<RuleLines> {
    if ranges.len() <= limit {
        return ranges.to_vec();
    }
    let gaps: Vec<i64> = ranges.windows(2).map(|pair| pair[1].start as i64 - pair[0].end as i64).collect();
    let bridges = ranges.len() - limit;
    let mut ordered = gaps.clone();
    ordered.sort_unstable();
    let threshold = ordered[bridges - 1];
    // Gaps as small as the last one bridged are bridged evenly along the program.
    let tied = gaps.iter().filter(|gap| **gap == threshold).count();
    let quota = bridges - gaps.iter().filter(|gap| **gap < threshold).count();
    let (mut seen, mut taken) = (0usize, 0usize);
    let bridged: Vec<bool> = gaps
        .iter()
        .map(|gap| {
            if *gap != threshold {
                return *gap < threshold;
            }
            seen += 1;
            if (seen * quota) / tied == taken {
                return false;
            }
            taken += 1;
            true
        })
        .collect();
    let mut merged: Vec<RuleLines> = vec![];
    for (index, range) in ranges.iter().enumerate() {
        match merged.last_mut() {
            Some(previous) if index > 0 && bridged[index - 1] => previous.end = range.end,
            _ => merged.push(*range),
        }
    }
    merged
}

fn count(value: u64) -> String {
    grouped_decimal(value as f64)
}

/// Where the moves are: the one line, or how many there are and the worst of them, as its rule
/// names it ("fastest", "deepest", "first").
fn place_text(line_count: u64, worst: &str, line: usize) -> String {
    if line_count == 1 {
        return format!("At line {}.", count(line as u64));
    }
    format!("{} lines, the {worst} at line {}.", count(line_count), count(line as u64))
}

/// An operation's own NC: NC it keeps, from a file or PCB conversion, rather than NC generated
/// for the machine, which its rules need not check and which sets no spindle speed. None for
/// generated NC and for NC that does not resolve, which its own diagnostic reports.
fn own_nc(operation: &Operation, plate: &Setup, kit: &MachineDefinition) -> Option<String> {
    let kind = kind_of(operation);
    if kind.generated {
        return None;
    }
    (kind.resolve)(operation, plate, &kept_nc_context(kit)).ok().map(|resolved| resolved.nc)
}

/// What an operation's own NC leaves set, from a fresh start.
fn operation_end(operation: &Operation, plate: &Setup, kit: &MachineDefinition) -> ProgramStart {
    match own_nc(operation, plate, kit) {
        Some(nc) => program_end(&program_lines(&nc), &FRESH_START),
        None => FRESH_START,
    }
}

/// What each of a setup's operations starts with: what the operations before it leave set.
fn operation_starts(plate: &Setup, kit: &MachineDefinition) -> Vec<ProgramStart> {
    let mut start = FRESH_START;
    plate
        .operations
        .iter()
        .map(|operation| {
            let own = start.clone();
            let end = operation_end(operation, plate, kit);
            start = ProgramStart { spindle_speed: end.spindle_speed.or(start.spindle_speed) };
            own
        })
        .collect()
}

/// What an operation of a setup starts with: what the operations before it leave set. `kit`
/// defaults to the setup's (`definition_for_setup`); a fresh start on a machine no machine definition has.
pub fn operation_start(plate: &Setup, operation_id: &str, kit: Option<&MachineDefinition>) -> ProgramStart {
    let Some(kit) = kit.or_else(|| definition_for_setup(plate)) else { return FRESH_START };
    match plate.operations.iter().position(|item| item.id == operation_id) {
        Some(index) => operation_starts(plate, kit).swap_remove(index),
        None => FRESH_START,
    }
}

/// Where the tool is when the program reaches a line: where the last move before it ends.
fn position_at(segments: &[GCodeSegment], line: usize) -> Option<Point3> {
    let index = segments.partition_point(|segment| segment.line <= line);
    index.checked_sub(1).map(|index| segments[index].end)
}

fn report(severity: Severity) -> fn(String, String, DiagnosticDetails) -> Diagnostic {
    match severity {
        Severity::Error => |code, message, details| error(code, message, details),
        _ => |code, message, details| warning(code, message, details),
    }
}

/// What the setup's operations break of their machine's program rules, as the project reports
/// them: each issue with the lines it is on, and the fix its rule suggests for an NC file's
/// operation, whose NC is its own to change.
fn program_violations(
    kit: &MachineDefinition,
    plate: &Setup,
    compiled: &CompiledSetup,
    settings: &RuleSettings,
    origin: Option<Point3>,
) -> Vec<Diagnostic> {
    let starts = operation_starts(plate, kit);
    let rules = rules_of::<ProgramStage>(Some(kit));
    let mut violations = vec![];
    for (operation, start) in plate.operations.iter().zip(starts) {
        let Some(nc) = own_nc(operation, plate, kit) else { continue };
        let subject = program_subject(&nc, Some(start));
        let run = RuleRun { settings: Some(settings), ..RuleRun::default() };
        for failure in run_rules(&rules, [&subject], &run) {
            let rule = failure.rule;
            let finding = failure.finding();
            let issue_lines = finding_lines(&finding);
            let span = compiled.spans.iter().find(|item| item.operation_id == operation.id);
            // Lines of an operation the program leaves out are nowhere in it.
            let offset = span
                .filter(|span| span.body_start_line <= span.end_line)
                .map(|span| span.body_start_line - 1);
            let at = offset.zip(issue_lines.first()).and_then(|(offset, first)| {
                position_at(&compiled.program.segments, offset + *first as usize)
            });
            let places: Vec<Place> = at.and_then(|at| place_at(origin, at)).into_iter().collect();
            let resolution = finding.fixes.first().map(|fix| fix.resolution);
            let fix = match (&operation.source, resolution) {
                (OperationSource::File(_), Some(resolution)) => Some(QuickFix::ResolveRule {
                    operation_id: operation.id.clone(),
                    rule: rule.id().to_owned(),
                    resolution,
                }),
                _ => None,
            };
            // The rules read the NC the operation resolves to; the message names its own lines.
            let own: Vec<usize> = issue_lines
                .iter()
                .map(|line| own_line(operation, &kit.tool_numbers, *line as usize))
                .collect();
            let severity = if failure.failure.severity == openspindle_rules::ReportedSeverity::Error {
                Severity::Error
            } else {
                Severity::Warning
            };
            let lines = match offset {
                None => vec![],
                Some(offset) => coarsen(
                    &failure
                        .failure
                        .lines
                        .iter()
                        .map(|range| RuleLines {
                            start: offset as u64 + range.start,
                            end: offset as u64 + range.end,
                        })
                        .collect::<Vec<_>>(),
                    SHOWN_RANGES,
                ),
            };
            violations.push(report(severity)(
                rule.id().to_owned(),
                format!("{} {} of {}.", finding.text.problem, capitalize(&lines_text(&own)), operation.name),
                DiagnosticDetails {
                    advice: Some(suggestion(&finding).unwrap_or_else(|| IGNORE.to_owned())),
                    places: Some(places),
                    lines: Some(lines),
                    line: own.first().map(|line| *line as u64),
                    fix,
                    ..DiagnosticDetails::about(operation_subject(&operation.id))
                },
            ));
        }
    }
    violations
}

/// A point of the program, which counts from the work origin, on the bed; nowhere where the setup
/// does not place its work origin.
fn place_at(origin: Option<Point3>, at: Point3) -> Option<Place> {
    let [ox, oy, oz] = origin?;
    Some(Place::Point { at: [ox + at[0], oy + at[1], oz + at[2]] })
}

/// A move rule's or a tool length rule's failure as a violation: about its operation (the setup,
/// for the program's own lines), at its worst move, named by its line in the operation's own NC.
fn move_violation<S>(
    kit: &MachineDefinition,
    plate: &Setup,
    compiled: &CompiledSetup,
    origin: Option<Point3>,
    result: &RuleResult<'_, '_, S>,
) -> Diagnostic
where
    S: RuleStage<Subject = MoveSubject, Details = ()>,
{
    let (rule, failure) = (result.rule, &result.failure);
    let operation_id = failure.first.operation_id.as_deref();
    let operation = operation_id.and_then(|id| plate.operations.iter().find(|item| item.id == id));
    // A Map keeps the last span of an id.
    let span = operation_id
        .and_then(|operation_id| compiled.spans.iter().rev().find(|span| span.operation_id == operation_id));
    let worst = failure.worst;
    // Lines are the operation's own, as its NC numbers them.
    let resolved = span.map(|span| worst.segment.line as i64 - span.body_start_line as i64 + 1);
    let line = match (resolved, operation) {
        (None, _) => worst.segment.line,
        (Some(resolved), Some(operation)) => own_line(operation, &kit.tool_numbers, resolved.max(0) as usize),
        (Some(resolved), None) => resolved.max(0) as usize,
    };
    let text = result.explain();
    let named = text.worst.as_deref().unwrap_or("first");
    let subject = operation.map_or("The program", |operation| operation.name.as_str());
    let message = format!("{subject} {}. {}", text.problem, place_text(failure.count, named, line));
    let severity = if failure.severity == openspindle_rules::ReportedSeverity::Error {
        Severity::Error
    } else {
        Severity::Warning
    };
    let places = place_at(origin, worst.segment.end);
    report(severity)(
        rule.id().to_owned(),
        message,
        DiagnosticDetails {
            advice: Some(text.advice.unwrap_or_else(|| IGNORE.to_owned())),
            places: Some(places.into_iter().collect()),
            lines: Some(coarsen(&failure.lines, SHOWN_RANGES)),
            line: Some(line as u64),
            ..DiagnosticDetails::about(
                operation.map_or(SETUP_SUBJECT, |operation| operation_subject(&operation.id)),
            )
        },
    )
}

/// Checks a setup's compiled program against the move rules and its machine's program rules, as
/// a project's settings report them: each rule its moves break, per operation (a tool length
/// rule, per operation and tool, against the setup's tool table and `library`), with how often
/// and where, and each program rule the operations' own NC breaks, even an operation the program
/// leaves out. Heights are measured over the stock's footprint (widened by the tool's radius,
/// where its side reaches), so moves beside the stock, such as a tool change's, do not count;
/// without stock, below Z0 over the extent of the cutting moves. The probe's feed moves, moves
/// straight up (retracts) and moves straight down where earlier cuts reach at least as deep at
/// the tool's axis cut nothing. After a lift to the machine's clearance (a `G53` move of Z
/// alone, which compiling adds between operations) and at the start, the tool travels above
/// everything until a move sets Z. Pure; it reports, and the Job tab's checks let errors block
/// Run.
pub fn check_design_rules(
    plate: &Setup,
    compiled: &CompiledSetup,
    settings: &RuleSettings,
    library: &[Tool],
) -> DesignRuleCheck {
    let mut notes: Vec<String> = vec![];
    let segments = &compiled.program.segments;
    let kit = definition_for_setup(plate);
    let order = |operation_id: Option<&str>| -> i64 {
        operation_id
            .and_then(|id| plate.operations.iter().rposition(|operation| operation.id == id))
            .map_or(-1, |index| index as i64)
    };
    let move_rules = rules_of::<MoveStage>(kit);
    let tool_length_rules = rules_of::<ToolLengthStage>(kit);
    let rule_order: Vec<&str> = move_rules
        .iter()
        .map(|rule| rule.id())
        .chain(tool_length_rules.iter().map(|rule| rule.id()))
        .chain(rules_of::<ToolDiameterStage>(kit).iter().map(|rule| rule.id()))
        .chain(rules_of::<ProgramStage>(kit).iter().map(|rule| rule.id()))
        .collect();
    let rule_index =
        |id: &str| rule_order.iter().position(|item| *item == id).map_or(-1, |index| index as i64);
    let sorted = |mut violations: Vec<Diagnostic>| {
        violations.sort_by_key(|violation| {
            (
                violation.severity != Severity::Error,
                order(diagnostic_operation(violation)),
                rule_index(&violation.code),
            )
        });
        violations
    };
    // A setup on a machine no machine definition has has no program, and its compile says why.
    let Some(kit) = kit else { return DesignRuleCheck { violations: Vec::new(), notes } };
    let (resolved, table) = (plate.resolved(), kit.table());
    let origin = work_origin(&resolved, &table).ok();
    let programs = program_violations(kit, plate, compiled, settings, origin);
    for operation in &plate.operations {
        let checked = compiled
            .spans
            .iter()
            .any(|span| span.operation_id == operation.id && span.body_start_line <= span.end_line);
        if !checked {
            notes.push(format!(
                "{}'s moves are not checked: its problems keep it out of the program.",
                operation.name
            ));
        }
    }
    if compiled.mode == CompileMode::Empty {
        notes.push("No moves are checked: the setup has no program.".to_owned());
        return DesignRuleCheck { violations: sorted(programs), notes };
    }
    let region = match stock_region(&kit.tool_numbers, plate, (&resolved, &table), segments) {
        Ok(Some(region)) => region,
        Ok(None) => {
            notes.push("No moves are checked: the setup has no stock and nothing cuts.".to_owned());
            return DesignRuleCheck { violations: sorted(programs), notes };
        }
        Err(problem) => {
            notes.push(format!("No moves are checked: {problem}"));
            return DesignRuleCheck { violations: sorted(programs), notes };
        }
    };
    let under_stock = max_depth_under_stock();
    if region.bottom.is_none() && under_stock.setting(settings).0 != RuleSeverity::Ignore {
        notes.push(format!("{} is not checked: the setup has no stock.", under_stock.label()));
    }

    let (subjects, reached) =
        move_subjects(&kit.tool_numbers, compiled, &region, &SetupTools::of(plate, library));
    let group = |subject: &MoveSubject| subject.operation_id.clone().unwrap_or_default();
    let run = RuleRun { settings: Some(settings), group: Some(&group), ..RuleRun::default() };
    // The tool length rules fail once per operation and tool.
    let by_tool = |subject: &MoveSubject| {
        let number = subject.tool.as_ref().and_then(|tool| tool.number);
        format!("{} {}", group(subject), tool_number_text(number))
    };
    let tool_run = RuleRun { group: Some(&by_tool), ..run };
    let moves = run_rules(&move_rules, &subjects, &run);
    let lengths = run_rules(&tool_length_rules, &subjects, &tool_run);
    let mut violations: Vec<Diagnostic> =
        moves.iter().map(|result| move_violation(kit, plate, compiled, origin, result)).collect();
    violations.extend(lengths.iter().map(|result| move_violation(kit, plate, compiled, origin, result)));
    // A move without a tool diameter fails once per operation.
    let by_operation = |subject: &ToolMoveSubject| subject.operation_id.clone().unwrap_or_default();
    let diameter_run = RuleRun { settings: Some(settings), group: Some(&by_operation), ..RuleRun::default() };
    let diameter_rules = rules_of::<ToolDiameterStage>(Some(kit));
    let diameters = run_rules(&diameter_rules, &reached, &diameter_run);
    violations.extend(diameters.iter().map(|result| diameter_violation(kit, plate, compiled, result)));
    violations.extend(programs);
    DesignRuleCheck { violations: sorted(violations), notes }
}
