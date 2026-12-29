//! PCB operations' rules: their programs keep KiCad's plot origin, so they must be
//! plotted from the board's bottom-left corner and their cuts must land on the stock.

use openspindle_rules::RuleText;

use super::plot_origin::plot_origin;
use crate::compile::stock_depth::stock_cuts;
use crate::diagnostics::{Place, operation_subject};
use crate::geometry::frame::translation;
use crate::geometry::rect::{Rect, box_rect, contains, map_rect, rect_at};
use crate::operations::operation::OperationSource;
use crate::rules::diagnostics::edit_operation;
use crate::rules::stages::{DiagnosticDetails, OperationRuleSubject, OperationStage, StageRule};
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

fn mm(value: f64) -> String {
    format_millimetres(parse_number(&fixed(value, 2)))
}

/// A rectangle's X and Y ranges, to hundredths: "X -67.4…-1.73, Y -101.47…-74.4".
fn ranges(rect: &Rect) -> String {
    format!("X {}…{}, Y {}…{}", mm(rect.min[0]), mm(rect.max[0]), mm(rect.min[1]), mm(rect.max[1]))
}

/// Where a PCB operation's cuts leave the stock.
struct BeyondStock {
    /// The cuts, on the bed.
    area: Place,
    /// The cuts and the stock from the work origin.
    cuts: Rect,
    stock: Rect,
    /// Whether the cuts miss the stock altogether.
    apart: bool,
}

/// Where a PCB operation's cuts leave the stock as placed: on the bed, and with the stock from the
/// work origin, which stands for the origin KiCad plotted the program from; whether they miss the
/// stock altogether. None for another operation, without stock or cuts, or with its cuts on the
/// stock.
fn board_beyond_stock(subject: &OperationRuleSubject<'_>) -> Option<BeyondStock> {
    if !matches!(subject.operation.source, OperationSource::Pcb(_)) {
        return None;
    }
    let placed = stock_cuts(subject)?;
    let stock = subject.setup.stock_box()?;
    let cuts = box_rect(&placed.area);
    let origin = subject.setup.work_origin().ok()?;
    let on_table =
        rect_at([stock.min[0], stock.min[1]], [stock.max[0] - stock.min[0], stock.max[1] - stock.min[1]]);
    if contains(&on_table, cuts) {
        return None;
    }
    let from_origin = translation([-origin[0], -origin[1]]);
    Some(BeyondStock {
        area: placed.place(),
        cuts: map_rect(&cuts, &from_origin),
        stock: map_rect(&on_table, &from_origin),
        apart: cuts.max[0] < on_table.min[0]
            || cuts.max[1] < on_table.min[1]
            || cuts.min[0] > on_table.max[0]
            || cuts.min[1] > on_table.max[1],
    })
}

/// How far below the plot origin a coordinate may lie, as rounding leaves it, mm.
const BELOW_ORIGIN: f64 = 0.05;

/// How far from the plot origin a board outline may start, mm.
const OUTLINE_FROM_ORIGIN: f64 = 0.5;

/// Why a PCB operation's file was not plotted from a drill/place file origin on the board's
/// bottom-left corner: plotted from the page origin; with coordinates left of or below its
/// origin; or, for the board outline, which reaches the board's corner, starting away from it.
/// None where it was, or the file does not tell.
fn plot_origin_problem(subject: &OperationRuleSubject<'_>) -> Option<String> {
    let OperationSource::Pcb(source) = &subject.operation.source else { return None };
    let data = &source.data;
    let origin = plot_origin(data);
    if origin.page_origin {
        return Some(
            "was plotted from KiCad's page origin rather than the drill/place file origin".to_owned(),
        );
    }
    let [x, y] = origin.min?;
    if x < -BELOW_ORIGIN || y < -BELOW_ORIGIN {
        let reach = if x < -BELOW_ORIGIN { format!("X {}", mm(x)) } else { format!("Y {}", mm(y)) };
        return Some(format!(
            "reaches {reach} mm, left of or below its origin, so its drill/place file origin is not on the board's bottom-left corner"
        ));
    }
    if data.file.role == "outline" && (x > OUTLINE_FROM_ORIGIN || y > OUTLINE_FROM_ORIGIN) {
        return Some(format!(
            "starts at X {}, Y {} mm from its origin, so its drill/place file origin is not on the board's bottom-left corner",
            mm(x),
            mm(y)
        ));
    }
    None
}

/// PCB operations, whose programs keep KiCad's plot origin: plotted from the board's bottom-left
/// corner, their cuts must land on the stock.
pub fn pcb_rules<'a>() -> Vec<StageRule<OperationStage<'a>>> {
    vec![
        StageRule::<OperationStage>::warning(
            "pcb/plot-origin",
            "PCB Plotted from Its Bottom-Left Corner",
            "Gerber and drill files plotted from a drill/place file origin on the board's bottom-left corner machine from that corner, which the work origin then stands for, as the stock's front-left corner.",
            |subject, _| plot_origin_problem(subject).is_none(),
            |failure| {
                let first = failure.first;
                RuleText {
                    problem: format!(
                        "{} {}.",
                        first.operation.name,
                        plot_origin_problem(first)
                            .unwrap_or_else(|| "was not plotted from the board's bottom-left corner".to_owned())
                    ),
                    advice: Some("In KiCad, put the drill/place file origin on the board's bottom-left corner (Place › Drill/Place File Origin), plot with Use drill/place file origin and the drill files from the same origin, then replace this operation's file.".to_owned()),
                    worst: None,
                    details: DiagnosticDetails { about: Some(operation_subject(&first.operation.id)), places: None, reason: None },
                }
            },
        )
        .configurable()
        .fixes(edit_operation()),
        StageRule::<OperationStage>::warning(
            "pcb/outside-stock",
            "PCB on the Stock",
            "A PCB program keeps the origin KiCad plotted it from. Plotted from the page origin rather than a drill/place file origin at the work origin, the board lands beside the stock.",
            |subject, _| board_beyond_stock(subject).is_none(),
            |failure| {
                let first = failure.first;
                let beyond = board_beyond_stock(first);
                let name = &first.operation.name;
                let problem = match &beyond {
                    Some(beyond) => format!(
                        "{name} {}: {} mm from the work origin, where the stock is {}.",
                        if beyond.apart { "cuts outside the stock" } else { "reaches beyond the stock" },
                        ranges(&beyond.cuts),
                        ranges(&beyond.stock)
                    ),
                    None => format!("{name} reaches beyond the stock."),
                };
                RuleText {
                    problem,
                    advice: Some("In KiCad, put the drill/place file origin where the work origin falls relative to the board (Place › Drill/Place File Origin), plot with Use drill/place file origin and drill files from the same origin, then replace this operation's file.".to_owned()),
                    worst: None,
                    details: DiagnosticDetails {
                        about: Some(operation_subject(&first.operation.id)),
                        places: Some(beyond.map(|beyond| vec![beyond.area]).unwrap_or_default()), reason: None
                    },
                }
            },
        )
        .fixes(edit_operation()),
    ]
}
