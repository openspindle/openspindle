//! What a setup's models need of each other (the setup stage): pins only in holes that nothing
//! covers, a stock the jaw of the model that holds it closes on, and a fixture where its
//! program's setup has it. Each is read from the setup's assembly, placed (`Joint`): the pins
//! from the mates that put them in holes; nothing is per fixture type.

use openspindle_rules::{RuleFixes, RuleText};

use super::composition::table_of;
use super::setup::Setup;
use super::snap_points::{Stand, stands};
use crate::diagnostics::QuickFix;
use crate::geometry::millimetres::EPSILON;
use crate::geometry::vec3::{dot, minus};
use crate::machines::catalog::definition_of_assembly;
use crate::models::composition::{
    Assembly, Category, Constraint, Entity, GeometryRef, JointMotion, JointState, ModelSource, NodeId,
    NodePath, NodeRef, Occurrence, OccurrenceSource, OwnRef, Relation, Resolved, resolve,
};
use crate::models::geometry::BOX_FACES;
use crate::models::model::box_corners;
use crate::models::naming::numbered_names;
use crate::primitives::Point3;
use crate::rules::stages::{SetupRuleSubject, SetupStage, StageRule};
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

/// How far what a slide is set to may be outside its range and still fit, mm: no more than a
/// model's and a vise's play.
pub const FIT_TOLERANCE: f64 = 0.2;

fn mm(value: f64) -> String {
    format_millimetres(parse_number(&fixed(value, 2)) + 0.0)
}

/// A setup's assembly, resolved, its table (None on a machine no machine definition has), and the names its occurrences
/// are shown by.
struct Placement<'a> {
    plate: &'a Setup,
    resolved: Resolved,
    table: Option<NodeRef>,
}

impl<'a> Placement<'a> {
    fn of(plate: &'a Setup) -> Self {
        Self { plate, resolved: plate.resolved(), table: plate.table().ok() }
    }

    /// The occurrences, each with the name the setup shows it by: repeated fixtures are numbered in order
    /// (Clamp, Clamp 2) among all the setup's fixtures, as its tree lists them.
    fn uses(&self) -> Vec<(&'a Occurrence, String)> {
        let uses = self.plate.assembly.occurrences();
        let source = self.plate.source();
        let fixture = |member: &Occurrence| member.is_of(Category::Fixture, &source);
        let fixtures = uses.iter().filter(|member| fixture(member));
        let mut numbered = numbered_names(fixtures.map(|member| member.name.as_str())).into_iter();
        uses.into_iter()
            .map(|member| {
                let name = match fixture(member) {
                    true => numbered.next().unwrap_or_else(|| member.name.clone()),
                    false => member.name.clone(),
                };
                (member, name)
            })
            .collect()
    }

    /// The name an occurrence is shown by.
    fn name(&self, use_id: &NodeId) -> String {
        self.uses()
            .into_iter()
            .find(|(member, _)| member.id == *use_id)
            .map_or_else(|| use_id.to_string(), |(_, name)| name)
    }

    /// The unsuppressed occurrences placed on the machine (all but the machine).
    fn members(&self) -> Vec<(&'a Occurrence, String)> {
        self.uses()
            .into_iter()
            .filter(|(member, _)| !member.suppressed && member.id != self.plate.assembly.machine.id)
            .collect()
    }
}

/// The models with a pin in a hole something else covers, with what covers it: a pin whose
/// occurrence is mated into a hole (`Constraint::Concentric`), with something other than the two models
/// standing over that hole higher, from the pin's height down (an MDF bed over the aluminium
/// bed's). A pin mated into a hole nothing covers is seated; a model mated otherwise is not
/// pinned.
fn pins_covered(placement: &Placement<'_>) -> Vec<(String, String)> {
    let (resolved, Some(table)) = (&placement.resolved, &placement.table) else { return Vec::new() };
    let stands = stands(resolved, table);
    let covering = |member: &Occurrence, pin: &OwnRef, hole: &GeometryRef| -> Option<NodeId> {
        let pin = resolved.point_in(&pin.of(&member.id), table).ok()?.position;
        let hole_at = resolved.point_in(hole, table).ok()?.position;
        let over = |stand: &&Stand| {
            stand.node.occurrence != hole.occurrence
                && stand.node.occurrence != member.id
                && (stand.min[0]..=stand.max[0]).contains(&hole_at[0])
                && (stand.min[1]..=stand.max[1]).contains(&hole_at[1])
                && stand.max[2] > hole_at[2] + EPSILON
                && stand.min[2] <= pin[2] + EPSILON
        };
        stands.iter().find(over).map(|stand| stand.node.occurrence.clone())
    };
    placement
        .members()
        .into_iter()
        .filter_map(|(member, name)| {
            let Some(Relation::Constrained { constraints: mates, .. }) = &member.relation else {
                return None;
            };
            let cover = mates.iter().find_map(|mate| match mate {
                Constraint::Concentric { own, other } => covering(member, own, other),
                _ => None,
            })?;
            Some((name, placement.name(&cover)))
        })
        .collect()
}

/// A model with a jaw that does not close on the stock it holds: by how much the stock is too
/// wide for it (> 0) or too narrow (< 0), the stock's size along the jaw's slide, what it opens
/// from and to, and what it is set to open to when it is not at an end of its travel.
struct Misfit {
    name: String,
    by: f64,
    size: f64,
    min: f64,
    max: f64,
    set: Option<f64>,
}

/// Where a box reaches along a direction: from where it starts to where it ends.
fn extent(corners: [Point3; 8], along: Point3) -> (f64, f64) {
    let at = |corner: Point3| (0..3).map(|axis| corner[axis] * along[axis]).sum::<f64>();
    let values = corners.map(at);
    (
        values.iter().copied().fold(f64::INFINITY, f64::min),
        values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    )
}

/// Where a jaw (the node `path` of `member`'s model) closes on the stock (`stock`): the touch the
/// setup gives it, else the touch of its face (`face`, the point its machine definition names, `DefinitionJaw`) on
/// the stock's side facing back at it, the box face whose normal is opposite the face's. None
/// where its machine definition names no face of this jaw, or the stock has no such side.
fn closing_touch(
    resolved: &Resolved,
    member: &Occurrence,
    path: &NodePath,
    face: Option<&OwnRef>,
    stock: &NodeRef,
) -> Option<JointState> {
    if let Some(touch @ JointState::Contact { other, .. }) = member.joints.get(path)
        && other.occurrence == stock.occurrence
    {
        return Some(touch.clone());
    }
    let face = face.filter(|face| face.node == *path)?;
    let jaw = resolved.node(&NodeRef::new(&member.id, path.clone())).ok()?;
    let face_axis =
        jaw.points.iter().find(|held| Entity::point(&held.point.id) == face.entity)?.point.direction?;
    // An accessory's face normal and a box face's are exact (C-6's frames): opposite is exactly so.
    let facing = |direction: Point3, along: Point3| dot(direction, along) == -1.0;
    let stock_frame = resolved.frame(stock).ok()?;
    let side = BOX_FACES.into_iter().find(|side| {
        let (index, max) = side.side();
        let mut normal = [0.0; 3];
        normal[index] = if max { 1.0 } else { -1.0 };
        facing(stock_frame.turn(normal), face_axis)
    })?;
    Some(JointState::Contact { own: face.clone(), other: GeometryRef::new(stock, side.entity()) })
}

/// The models whose jaw (a part that slides) is not closed on the stock they hold, beyond
/// `FIT_TOLERANCE`: where the touch of its named face on the stock (`closing_touch`) puts it against
/// where it is. A jaw the setup closes on the stock (`JointState::Touch`) misfits only beyond its
/// travel (`Problem::JointLimit`); one set to open so far (`JointState::Value`, as Fusion's design
/// may have it) misfits where it is not open as far as the stock needs. A stock is held by the
/// models its placement names.
fn misfits(placement: &Placement<'_>) -> Vec<Misfit> {
    let (resolved, Some(table)) = (&placement.resolved, &placement.table) else { return Vec::new() };
    let Some(stock_use) = placement.plate.assembly.stock_occurrence() else { return Vec::new() };
    let stock = NodeRef::root(&stock_use.id);
    let Some((stock_box, stock_frame)) = resolved
        .node(&stock)
        .ok()
        .and_then(|node| node.bounding_box)
        .zip(resolved.frame_in(&stock, table).ok())
    else {
        return Vec::new();
    };
    let held_by = |member: &Occurrence| {
        stock_use
            .relation
            .iter()
            .flat_map(|relation| relation.references())
            .any(|on| on.occurrence == member.id)
    };
    let source = placement.plate.source();
    let mut found = Vec::new();
    for (member, name) in placement.members() {
        let OccurrenceSource::Model { id } = &member.model else { continue };
        let Some(model) = source.model(id) else { continue };
        if !held_by(member) {
            continue;
        }
        for (path, node) in model.root.nodes() {
            let JointMotion::Slider { axis, min, max } = node.joint else { continue };
            let face = definition_of_assembly(&placement.plate.assembly, &source).and_then(|kit| kit.jaw(id));
            let Some(touch) = closing_touch(resolved, member, &path, face, &stock) else { continue };
            let jaw = NodeRef::new(&member.id, path.clone());
            let mut closed = placement.plate.assembly.clone();
            let Some(slot) = closed.find_mut(&member.id) else { continue };
            slot.joints.insert(path.clone(), touch);
            let Some(needed) = resolve(&closed, &source).node(&jaw).ok().and_then(|node| node.joint) else {
                continue;
            };
            // A jaw posed where Fusion has it slides from its pose: how far that is from where it is
            // closed, along its slide, is where it is set.
            let posed = member.transform_overrides.get(&path).map_or(0.0, |pose| {
                dot(minus(pose.origin, node.transform.origin), node.transform.turn(axis))
            });
            let needed = posed + needed;
            let set = match member.joints.get(&path) {
                Some(JointState::Contact { .. }) => needed.clamp(min, max),
                _ => posed + resolved.node(&jaw).ok().and_then(|node| node.joint).unwrap_or(0.0),
            };
            let by = needed - set;
            if by.abs() <= FIT_TOLERANCE {
                continue;
            }
            let Ok(frame) = resolved.frame_in(&jaw, table) else { continue };
            let (near, far) =
                extent(box_corners(&stock_box).map(|corner| stock_frame.apply(corner)), frame.turn(axis));
            let at_end = |end: f64| (set - end).abs() <= FIT_TOLERANCE;
            let clamped = if by > 0.0 { at_end(max) } else { at_end(min) };
            found.push(Misfit {
                name: name.clone(),
                by,
                size: far - near,
                min,
                max,
                set: (!clamped).then_some(set),
            });
        }
    }
    found
}

/// The occurrences whose relation differs from the one their program's setup gave them
/// (`Occurrence::imported`) where that puts them elsewhere, with the names the setup shows them by.
/// The work origin is not one: the machine's work offset places it.
fn moved(placement: &Placement<'_>) -> Vec<(String, String)> {
    let plate = placement.plate;
    let wcs = plate.assembly.wcs.as_ref();
    let frame = |setup: &Assembly, id: &NodeId| {
        let source = plate.source();
        let frame =
            resolve(setup, &source).frame_in(&NodeRef::root(id), &table_of(setup, &source).ok()?).ok()?;
        Some([frame.origin, frame.x, frame.y, frame.z])
    };
    placement
        .members()
        .into_iter()
        .filter(|(member, _)| Some(&member.id) != wcs)
        .filter_map(|(member, name)| {
            let relation = member.imported.as_ref()?;
            if member.relation.as_ref() == Some(relation) {
                return None;
            }
            let mut there = plate.assembly.clone();
            there.find_mut(&member.id)?.relation = Some(relation.clone());
            let (here, wanted) = (frame(&plate.assembly, &member.id)?, frame(&there, &member.id)?);
            let differs = here.iter().zip(&wanted).any(|(a, b)| (0..3).any(|i| (a[i] - b[i]).abs() > 0.001));
            differs.then(|| (member.id.as_str().to_owned(), name))
        })
        .collect()
}

fn setup_of<'a>(subject: &SetupRuleSubject<'a>) -> Option<&'a Setup> {
    subject.notice.is_none().then_some(subject.setup)
}

/// "Put it back where its program has it", for each fixture moved off its program's placement.
fn back_fixes<'a>() -> RuleFixes<SetupStage<'a>> {
    RuleFixes {
        offer: |failure| {
            moved(&Placement::of(failure.first.setup))
                .into_iter()
                .map(|(id, _)| QuickFix::FixtureFromProgram { fixture: id })
                .collect()
        },
        apply: None,
    }
}

/// Whether no jaw that holds the stock misfits it on `side` (> 0: too wide, < 0: too narrow).
fn fits(plate: &Setup, side: f64) -> bool {
    !misfits(&Placement::of(plate)).iter().any(|found| found.by * side > 0.0)
}

pub fn fixture_rules<'a>() -> Vec<StageRule<SetupStage<'a>>> {
    vec![
        StageRule::<SetupStage>::error(
            "fixture/pins-in-holes",
            "Fixture Pins in the Bed's Holes",
            "A fixture with locating pins goes where its pins have a hole to go in: where holes are covered, such as the aluminium bed's under an MDF bed with none there, its pins cannot go in and it does not sit where it is placed.",
            |subject, _| {
                setup_of(subject).is_none_or(|plate| pins_covered(&Placement::of(plate)).is_empty())
            },
            |failure| {
                let found = pins_covered(&Placement::of(failure.first.setup));
                let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
                let bed = found.first().map_or("bed", |(_, bed)| bed.as_str());
                RuleText::problem(format!(
                    "{} has locating pins for the bed's holes, which the {bed}'s top covers: set it up on a bed with its holes open.",
                    names.join(", ")
                ))
            },
        ),
        StageRule::<SetupStage>::error(
            "fixture/stock-too-wide",
            "Stock Fits the Vise",
            "A fixture with a slide clamping the stock opens only so far: a stock wider along its slide does not go in. Nor does one wider than the fixture is set to open, as Fusion's design may have it.",
            |subject, _| subject.notice.is_some() || fits(subject.setup, 1.0),
            |failure| {
                let found = misfits(&Placement::of(failure.first.setup));
                let Some(Misfit { name, by, size, max, set, .. }) =
                    found.into_iter().find(|found| found.by > 0.0)
                else {
                    return RuleText::problem(String::new());
                };
                RuleText::problem(match set {
                    Some(set) => format!(
                        "The stock is {} mm along the {name}'s slide, {} mm wider than it is open: it is set to {} mm.",
                        mm(size),
                        mm(by),
                        mm(set)
                    ),
                    None => format!(
                        "The stock is {} mm along the {name}'s slide, {} mm too wide for it: it opens to {} mm.",
                        mm(size),
                        mm(by),
                        mm(max)
                    ),
                })
            },
        ),
        StageRule::<SetupStage>::error(
            "fixture/stock-too-narrow",
            "Vise Closes on the Stock",
            "A fixture with a slide clamping the stock closes only so far: a stock narrower along its slide is not held. Nor is one narrower than the fixture is set to open, as Fusion's design may have it.",
            |subject, _| subject.notice.is_some() || fits(subject.setup, -1.0),
            |failure| {
                let found = misfits(&Placement::of(failure.first.setup));
                let Some(Misfit { name, by, size, min, set, .. }) =
                    found.into_iter().find(|found| found.by < 0.0)
                else {
                    return RuleText::problem(String::new());
                };
                RuleText::problem(match set {
                    Some(set) => format!(
                        "The stock is {} mm along the {name}'s slide, {} mm narrower than it is open: it is set to {} mm, so it does not close on the stock.",
                        mm(size),
                        mm(-by),
                        mm(set)
                    ),
                    None => format!(
                        "The stock is {} mm along the {name}'s slide, {} mm too narrow for it: it closes to {} mm.",
                        mm(size),
                        mm(-by),
                        mm(min)
                    ),
                })
            },
        ),
        StageRule::<SetupStage>::warning(
            "fixture/moved-from-program",
            "Fixture Where Its Program Has It",
            "Its program's setup places this fixture: moved since, it is no longer where the program was made for, and the toolpaths may cut into it.",
            |subject, _| setup_of(subject).is_none_or(|plate| moved(&Placement::of(plate)).is_empty()),
            |failure| {
                let found = moved(&Placement::of(failure.first.setup));
                let names: Vec<&str> = found.iter().map(|(_, name)| name.as_str()).collect();
                RuleText::problem(format!(
                    "{} is not where its program's setup has it: update the program's operations, or put it back.",
                    names.join(", ")
                ))
            },
        )
        .fixes(back_fixes()),
    ]
}
