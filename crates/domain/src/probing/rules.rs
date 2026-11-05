//! What Run needs of an anchored probing operation: the setup's anchors read from the connected
//! device, which the setup is set up for, and still matching the device's stored anchors.

use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_rules::{RuleFailure, RuleFixes, RuleText};

use crate::diagnostics::{QuickFix, SETUP_SUBJECT, Subject, operation_subject};
use crate::geometry::millimetres::EPSILON;
use crate::operations::operation::{OperationSource, ProbingSource};
use crate::rules::stages::{DiagnosticDetails, RunRuleSubject, RunStage, StageRule};
use crate::setup::machine::setup_anchors;

use super::placement::{PlacementContext, ProbePlacement, placement_context};
use super::tasks::outline::params::traces_edges;

/// An anchored probing operation among Run's subjects: the anchor it travels from, and where its
/// setup places it.
struct Anchored<'a> {
    anchor_id: String,
    plate: PlacementContext<'a>,
}

/// An anchored probing operation among Run's subjects (a grid, a touch-off or 3D probing from a
/// stored anchor, or an outline tracing edges, from the first): the anchor it travels from, and
/// where its setup places it; None for any other subject. An edges trace counts without anchors,
/// which it needs.
fn anchored_probing<'a>(subject: &RunRuleSubject<'a>) -> Option<Anchored<'a>> {
    let (Some(plate), Some(operation)) = (subject.setup, subject.operation) else { return None };
    let OperationSource::Probing(source) = &operation.source else { return None };
    let placement = match source {
        ProbingSource::Outline(outline) => {
            return traces_edges(&outline.params).then(|| Anchored {
                anchor_id: setup_anchors(&plate.assembly, &plate.source())
                    .into_iter()
                    .next()
                    .map_or_else(String::new, |anchor| anchor.id),
                plate: placement_context(plate),
            });
        }
        ProbingSource::Grid(grid) => &grid.params.placement,
        ProbingSource::SingleSurface(touch) => &touch.params.placement,
        ProbingSource::Origin(origin) => &origin.params.placement,
        ProbingSource::Inspection(inspection) => &inspection.params.placement,
    };
    match placement {
        ProbePlacement::Anchor(placement) => {
            Some(Anchored { anchor_id: placement.anchor_id.clone(), plate: placement_context(plate) })
        }
        ProbePlacement::ProbePosition(_) => None,
    }
}

/// An anchored probing operation's gates before Run: a failure stops its later ones.
const PROBING_CHAIN: &str = "probing";

/// What each of an anchored probing operation's failures offers: reading the device's anchors.
fn read_anchors<'a>() -> RuleFixes<RunStage<'a>> {
    RuleFixes { offer: |_| vec![QuickFix::ReadAnchors], apply: None }
}

/// What a probing operation's failure before Run is about: the operation.
fn about_operation(subject: &RunRuleSubject<'_>) -> Subject {
    subject.operation.map_or(SETUP_SUBJECT, |operation| operation_subject(&operation.id))
}

/// A failure's problem, about its first subject's operation.
fn about_first(failure: &RuleFailure<'_, RunRuleSubject<'_>>, problem: &str) -> RuleText<DiagnosticDetails> {
    RuleText {
        problem: problem.to_owned(),
        advice: None,
        worst: None,
        details: DiagnosticDetails {
            about: Some(about_operation(failure.first)),
            places: None,
            reason: None,
        },
    }
}

/// A live anchor configuration.
fn live_anchors(anchors: Option<&AnchorConfiguration>) -> Option<&AnchorConfiguration> {
    anchors.filter(|anchors| anchors.validate().is_ok())
}

fn rule<'a>(
    id: &'static str,
    label: &'static str,
    description: &'static str,
    test: fn(&RunRuleSubject<'a>, f64) -> bool,
    explain: openspindle_rules::Explain<RunStage<'a>>,
) -> StageRule<RunStage<'a>> {
    StageRule::error(id, label, description, test, explain).chain(PROBING_CHAIN).fixes(read_anchors())
}

/// What Run needs of an anchored probing operation (a grid, a touch-off or 3D probing from a
/// stored anchor, or an outline tracing edges): the setup's anchors read from the
/// connected device, which the setup is set up for, and still matching the device's stored
/// anchors. Generation blockers block Run as compile errors.
pub fn probing_run_rules<'a>() -> Vec<StageRule<RunStage<'a>>> {
    vec![
        rule(
            "probing/anchors-not-read",
            "Probing Anchors Read",
            "An anchored probing operation needs the setup's anchors read from the connected machine, which the setup is for.",
            |subject, _| {
                let Some(anchored) = anchored_probing(subject) else { return true };
                let Some(connected) =
                    subject.machine.connected_device_id.as_deref().filter(|device| !device.is_empty())
                else {
                    return false;
                };
                anchored.plate.device_id == Some(connected)
                    && !anchored.plate.anchors.is_empty()
                    && !anchored.plate.factory
            },
            |failure| {
                about_first(
                    failure,
                    "Use Read anchors to load this setup's connected machine settings before Run.",
                )
            },
        ),
        rule(
            "probing/live-anchors-unavailable",
            "Probing Anchors Loaded",
            "An anchored probing operation is checked against the connected machine's current stored anchors, which Read anchors loads.",
            |subject, _| {
                anchored_probing(subject).is_none()
                    || live_anchors(subject.machine.anchors.as_ref()).is_some()
            },
            |failure| {
                about_first(
                    failure,
                    "Use Read anchors to load the connected machine's current stored anchors before Run.",
                )
            },
        ),
        rule(
            "probing/anchors-changed",
            "Probing Anchors Unchanged",
            "The connected machine must still store the setup's anchors, the probing operation's among them, or for an anchor its user added, the first it is placed from.",
            |subject, _| {
                let Some(anchored) = anchored_probing(subject) else { return true };
                let plate = &anchored.plate;
                let (false, Some(_), Some(read)) = (
                    plate.anchors.is_empty(),
                    subject.machine.connected_device_id.as_deref().filter(|device| !device.is_empty()),
                    live_anchors(subject.machine.anchors.as_ref()),
                ) else {
                    return true;
                };
                let saved = |id: &str, x: f64, y: f64| {
                    plate.anchors.iter().any(|anchor| {
                        anchor.id == id && (anchor.x - x).abs() <= EPSILON && (anchor.y - y).abs() <= EPSILON
                    })
                };
                // An anchor its user added is the first device anchor plus its offset.
                let stored = match plate.anchors.first() {
                    Some(first) if plate.added.contains(&anchored.anchor_id) => first.id.as_str(),
                    _ => anchored.anchor_id.as_str(),
                };
                read.anchors.iter().any(|anchor| anchor.id == stored)
                    && read.anchors.iter().all(|anchor| saved(&anchor.id, anchor.x, anchor.y))
            },
            |failure| about_first(failure, "Stored anchors changed. Use Read anchors before Run."),
        ),
    ]
}
