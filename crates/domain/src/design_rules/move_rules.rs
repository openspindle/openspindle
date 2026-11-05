//! The rules a setup's moves keep where they reach into the stock.

use openspindle_rules::{RuleLimit, RuleText, RuleUnit};

use crate::primitives::{to_micrometre, tool_number_text};
use crate::rules::stages::{
    Descent, MoveStage, MoveSubject, MoveTool, StageRule, ToolDiameterStage, ToolLengthStage,
};
use openspindle_nc::numbers::{fixed, grouped_decimal, number_text, parse_number};

/// Less than this is float noise, or a cut that only grazes.
pub const EPSILON: f64 = 0.001;

/// A feed in words: "2,400", "12.5".
fn feed(value: f64) -> String {
    grouped_decimal(parse_number(&fixed(value, 1)))
}

/// A length in words, to the micrometre: "0.3".
fn mm(value: f64) -> String {
    number_text(to_micrometre(value))
}

/// What a move's depth is measured from: the stock top, or Z0 without stock.
fn top(under: Option<f64>) -> &'static str {
    if under.is_none() { "Z0" } else { "the stock top" }
}

fn line_of(subject: &MoveSubject) -> Vec<u64> {
    vec![subject.segment.line as u64]
}

fn text(problem: String, advice: Option<String>, worst: Option<&str>) -> RuleText<()> {
    RuleText { problem, advice, worst: worst.map(str::to_owned), details: () }
}

fn max_cutting_feed() -> StageRule<MoveStage> {
    StageRule::<MoveStage>::warning(
        "max-cutting-feed",
        "Max Cutting Feed",
        "The fastest feed a move may cut at.",
        |subject, limit| !subject.cutting || subject.segment.feed <= limit,
        |failure| {
            text(
                format!(
                    "cuts at up to {} mm/min, over the {} mm/min limit",
                    feed(failure.worst.segment.feed),
                    feed(failure.limit)
                ),
                Some(format!("Cut at {} mm/min or slower.", feed(failure.limit))),
                Some("fastest"),
            )
        },
    )
    .configurable()
    .limit(RuleLimit { unit: RuleUnit::MillimetresPerMinute, min: 1.0, max: 100_000.0, default: 2000.0 })
    .locate(line_of)
    .measure(|subject| subject.segment.feed)
}

fn max_plunge_rate() -> StageRule<MoveStage> {
    StageRule::<MoveStage>::warning(
        "max-plunge-rate",
        "Max Plunge Rate",
        "The fastest feed a move may go straight down into the stock at.",
        |subject, limit| {
            !subject.cutting || subject.descent != Descent::Plunge || subject.segment.feed <= limit
        },
        |failure| {
            text(
                format!(
                    "plunges at up to {} mm/min, over the {} mm/min limit",
                    feed(failure.worst.segment.feed),
                    feed(failure.limit)
                ),
                Some(format!("Plunge at {} mm/min or slower, or ramp in.", feed(failure.limit))),
                Some("fastest"),
            )
        },
    )
    .configurable()
    .limit(RuleLimit { unit: RuleUnit::MillimetresPerMinute, min: 1.0, max: 100_000.0, default: 300.0 })
    .locate(line_of)
    .measure(|subject| subject.segment.feed)
}

/// Passes without stock, which the design rule check notes.
pub fn max_depth_under_stock() -> StageRule<MoveStage> {
    StageRule::<MoveStage>::warning(
        "max-depth-under-stock",
        "Max Depth Under the Stock",
        "How far a cut may reach below the stock bottom, into what the stock lies on.",
        |subject, limit| !subject.cutting || subject.under.is_none_or(|under| under <= limit + EPSILON),
        |failure| {
            text(
                format!(
                    "cuts {} mm under the stock, over the {} mm limit",
                    mm(failure.worst.under.unwrap_or(0.0)),
                    mm(failure.limit)
                ),
                Some(format!("Cut no deeper than {} mm under the stock.", mm(failure.limit))),
                Some("deepest"),
            )
        },
    )
    .configurable()
    .limit(RuleLimit { unit: RuleUnit::Millimetres, min: 0.0, max: 1_000.0, default: 0.3 })
    .locate(line_of)
    .measure(|subject| subject.under.unwrap_or(0.0))
}

fn spindle_stopped_while_cutting() -> StageRule<MoveStage> {
    StageRule::<MoveStage>::warning(
        "spindle-stopped-while-cutting",
        "Spindle Stopped While Cutting",
        "A move cuts while the spindle is stopped, or turns without a speed.",
        |subject, _| !subject.cutting || subject.segment.spindle > 0.0,
        |_| {
            text(
                "cuts with the spindle stopped or without a speed".to_owned(),
                Some("Start the spindle with M3 and a speed before the cut.".to_owned()),
                None,
            )
        },
    )
    .configurable()
    .locate(line_of)
}

fn rapid_into_stock() -> StageRule<MoveStage> {
    StageRule::<MoveStage>::warning(
        "rapid-into-stock",
        "Rapid Move Into the Stock",
        "A rapid move (G0) goes into the stock.",
        |subject, _| !subject.segment.rapid || subject.descent == Descent::IntoCut,
        |failure| {
            let worst = failure.worst;
            let problem = match worst.under {
                None => format!("moves rapidly {} mm below Z0 where it cuts", mm(worst.depth)),
                Some(_) => format!("moves rapidly {} mm into the stock", mm(worst.depth)),
            };
            text(problem, Some("Move into the stock with G1 rather than G0.".to_owned()), Some("deepest"))
        },
    )
    .configurable()
    .locate(line_of)
    .measure(|subject| subject.depth)
}

/// The rules a setup's moves keep where they reach into the stock: the project's limits on feed,
/// plunge and depth under the stock, a turning spindle, and no rapid move into it.
pub fn move_rules() -> Vec<StageRule<MoveStage>> {
    vec![
        max_cutting_feed(),
        max_plunge_rate(),
        max_depth_under_stock(),
        spindle_stopped_while_cutting(),
        rapid_into_stock(),
    ]
}

/// How deep a tool cuts before its shank rubs the wall: its neck's length where the neck clears
/// the cut, else its flute length.
fn clear_length(tool: &MoveTool) -> Option<f64> {
    tool.neck_length.or(tool.flute_length)
}

/// A move's tool as messages name it: "T1 (Flat end mill Ø3.175)".
fn tool_text(tool: &MoveTool) -> String {
    format!("{} ({})", tool_number_text(tool.number), tool.name)
}

/// Whether a move cuts no deeper than a length of its tool; a tool that does not give the
/// length passes.
fn within(subject: &MoveSubject, length: fn(&MoveTool) -> Option<f64>) -> bool {
    !subject.cutting
        || subject.tool.as_deref().and_then(length).is_none_or(|length| subject.depth <= length + EPSILON)
}

/// The words for a tool length rule's failure: how deep the deepest move cuts with which tool,
/// past what length of it, and what happens then.
fn tool_length_text(
    worst: &MoveSubject,
    length: f64,
    name: &str,
    outcome: &str,
    advice: &str,
) -> RuleText<()> {
    let tool = worst.tool.as_deref().map(tool_text).unwrap_or_default();
    text(
        format!(
            "cuts {} mm below {} with {tool}, past its {} mm {name}, so {outcome}",
            mm(worst.depth),
            top(worst.under),
            mm(length)
        ),
        Some(format!("Use a tool with at least {} mm of {advice}.", mm(worst.depth))),
        Some("deepest"),
    )
}

fn tool_body_length() -> StageRule<ToolLengthStage> {
    StageRule::<ToolLengthStage>::error(
        "tool-length/holder",
        "Tool Body Length",
        "A cut reaches deeper below the stock top than its tool's body length, so the holder runs into the stock.",
        |subject, _| within(subject, |tool| tool.body_length),
        |failure| {
            let worst = failure.worst;
            let length = worst.tool.as_deref().and_then(|tool| tool.body_length).unwrap_or(0.0);
            tool_length_text(
                worst,
                length,
                "body length",
                "the holder runs into the stock",
                "body length below the holder",
            )
        },
    )
    .configurable()
    .chain("tool-length")
    .locate(line_of)
    .measure(|subject| subject.depth)
}

fn tool_flute_length() -> StageRule<ToolLengthStage> {
    StageRule::<ToolLengthStage>::warning(
        "tool-length/flutes",
        "Tool Flute Length",
        "A cut reaches deeper below the stock top than its tool's flute length (past a narrower neck, its shoulder length), so the shank rubs the wall.",
        |subject, _| within(subject, clear_length),
        |failure| {
            let worst = failure.worst;
            let tool = worst.tool.as_deref();
            let (length, name) = match tool.and_then(|tool| tool.neck_length) {
                Some(neck) => (neck, "shoulder length"),
                None => (tool.and_then(|tool| tool.flute_length).unwrap_or(0.0), "flute length"),
            };
            tool_length_text(worst, length, name, "the shank rubs the wall", "flute length")
        },
    )
    .configurable()
    .chain("tool-length")
    .locate(line_of)
    .measure(|subject| subject.depth)
}

/// The rules a setup's moves keep for the tool that makes them: none cuts deeper than the tool
/// reaches below its holder, nor, short of that, deeper than its flutes. A tool that does not
/// give a length is not tested against it.
pub fn tool_length_rules() -> Vec<StageRule<ToolLengthStage>> {
    vec![tool_body_length(), tool_flute_length()]
}

/// The moves the check reaches have tools with a diameter, which the move rules test them with;
/// a move without one is not checked.
pub fn tool_diameter_rules() -> Vec<StageRule<ToolDiameterStage>> {
    vec![
        StageRule::<ToolDiameterStage>::error(
            "tool-diameter-known",
            "Tool Diameter Known",
            "The move rules test a move with its tool's diameter: a move whose tool has none is not checked.",
            |subject, _| subject.diameter,
            |_| RuleText {
                problem: "cuts with a tool that has no diameter, so its moves are not checked".to_owned(),
                advice: Some("Give the tool a diameter.".to_owned()),
                worst: None,
                details: (),
            },
        )
        .locate(|subject| vec![subject.line as u64]),
    ]
}
