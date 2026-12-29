//! Whether a setup's machining reaches its stock: operations whose cuts all run
//! below the stock, or all above it.

use openspindle_rules::RuleText;

use super::compile::CompiledSetup;
use crate::diagnostics::{Place, operation_subject};
use crate::geometry::rect::Box3;
use crate::operations::kinds::operation_phase;
use crate::operations::operation::Phase;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::gcode::{GCodeSegment, Point3};
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

const EPSILON: f64 = 0.001;

fn mm(value: f64) -> String {
    format_millimetres(parse_number(&fixed(value, 3)))
}

/// The first segment on or after a line; the program's segments are in line order.
fn first_segment(segments: &[GCodeSegment], line: usize) -> usize {
    segments.partition_point(|segment| segment.line < line)
}

/// The box around the cuts on an operation's own lines of a compiled setup, in program
/// coordinates; None for an operation it does not run, or one that cuts nothing. Only cuts that
/// travel in X or Y count: plunges and through-cuts pass through the stock on the way. (Each call measures the operation's lines.)
fn measure_cuts(numbers: &ToolNumbers, compiled: &CompiledSetup, operation_id: &str) -> Option<Box3> {
    let span = compiled.spans.iter().find(|item| item.operation_id == operation_id)?;
    let segments = &compiled.program.segments;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let end = first_segment(segments, span.end_line + 1);
    let start = first_segment(segments, span.body_start_line).min(end);
    for segment in &segments[start..end] {
        let tool = segment.tool;
        if segment.rapid
            || numbers.is_probe((tool.fract() == 0.0).then_some(tool as i64))
            || (segment.end[0] - segment.start[0]).hypot(segment.end[1] - segment.start[1]) < EPSILON
        {
            continue;
        }
        for point in [segment.start, segment.end] {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
    }
    (max[2] != f64::NEG_INFINITY).then_some(Box3 { min, max })
}

/// A machining operation's cuts on the bed, with the stock bottom and top they are measured
/// against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockCuts {
    /// The box around the cuts, on the bed.
    pub area: Box3,
    pub bottom: f64,
    pub top: f64,
}

impl StockCuts {
    /// The cuts as a diagnostic's place.
    pub fn place(&self) -> Place {
        Place::Area { min: self.area.min, max: self.area.max }
    }
}

/// A machining operation's cuts on the bed, with the stock they are measured against; None
/// without stock, for a setup operation, or for one that cuts nothing.
pub fn stock_cuts(subject: &OperationRuleSubject<'_>) -> Option<StockCuts> {
    let stock = subject.setup.stock_box()?;
    if stock.max[2] <= stock.min[2] || operation_phase(subject.operation) == Phase::Setup {
        return None;
    }
    let cuts = measure_cuts(&subject.definition.tool_numbers, subject.compiled, &subject.operation.id)?;
    let origin = subject.setup.work_origin().ok()?;
    let bed = |point: Point3| -> Point3 { [0, 1, 2].map(|axis| origin[axis] + point[axis]) };
    Some(StockCuts {
        area: Box3 { min: bed(cuts.min), max: bed(cuts.max) },
        bottom: stock.min[2],
        top: stock.max[2],
    })
}

/// A failure about an operation's cuts.
fn cuts_text(subject: &OperationRuleSubject<'_>, problem: String) -> RuleText<DiagnosticDetails> {
    let cuts = stock_cuts(subject);
    RuleText {
        problem,
        advice: None,
        worst: None,
        details: DiagnosticDetails {
            about: Some(operation_subject(&subject.operation.id)),
            places: Some(cuts.map(|cuts| vec![cuts.place()]).unwrap_or_default()),
            reason: None,
        },
    }
}

/// Machining operations whose cuts all run below the stock, or all above it: their program's Z
/// zero is not where the setup's work origin puts it. CAM programs usually cut down from Z0 on
/// the stock top, so with the work origin on the stock bottom a shallow engraving would cut
/// through the stock into what is under it.
pub fn stock_depth_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        StageRule::<OperationStage>::warning(
            "stock-depth/below",
            "Cuts Reach the Stock from Above",
            "A machining operation whose cuts all run below the stock bottom has its program's Z zero somewhere the work origin does not put it.",
            |subject, _| stock_cuts(subject).is_none_or(|cuts| cuts.area.max[2] >= cuts.bottom - EPSILON),
            |failure| {
                let first = failure.first;
                let under = stock_cuts(first).map_or(0.0, |cuts| cuts.bottom - cuts.area.max[2]);
                let problem = format!(
                    "{} cuts only below the stock: its highest cut is {} mm under the stock bottom. Check the work origin's Z; programs usually cut down from Z0 on the stock top.",
                    first.operation.name,
                    mm(under)
                );
                cuts_text(first, problem)
            },
        ),
        StageRule::<OperationStage>::warning(
            "stock-depth/above",
            "Cuts Reach the Stock from Below",
            "A machining operation whose cuts all run above the stock top has its program's Z zero somewhere the work origin does not put it, or the stock is thinner than set.",
            |subject, _| stock_cuts(subject).is_none_or(|cuts| cuts.area.min[2] <= cuts.top + EPSILON),
            |failure| {
                let first = failure.first;
                let over = stock_cuts(first).map_or(0.0, |cuts| cuts.area.min[2] - cuts.top);
                let problem = format!(
                    "{} cuts only above the stock: its lowest cut is {} mm over the stock top. Check the work origin's Z and the stock height.",
                    first.operation.name,
                    mm(over)
                );
                cuts_text(first, problem)
            },
        ),
    ]
}
