//! An Autodesk Fusion setup on a setup (coordinate-model.md "What Fusion gives", composition audit §3
//! "Fusion setup"), as its post's setup and tree markers say it (`FusionSetupPlacement`).
//!
//! The program's stock, its part and its fixtures are occurrences of the setup's assembly, each placed
//! in the program's WCS where Fusion has it: the stock by its box, the part by where the WCS has
//! its design (or, without a part model, by the setup's model box), each fixture by its
//! frame, its parts posed and its joints set as Fusion has them. A fixture is the model of its
//! name (`fusion_key`) among the project's, the library's and the machine definitions'. The WCS is connected to the
//! machine once: by Part Position, its part attach point on the machine's table attach point
//! (Fusion's `O`, a point of the machine's model, plus the table attach point Fusion gives) moved
//! by the distances along the table's axes; else by a fixture of the program that the setup has
//! seated on the machine by its pins, the WCS where the fixture's frame puts it. Nothing is
//! measured from a box, guessed or turned to fit.
//!
//! Fusion names the points of a box along the WCS axes (its stock box, the post's
//! `getWorkpiece()`, is along them), as its ManufacturingWorkflowAPISample spells them out:
//!
//! | Fusion | X | Y | Z |
//! |---|---|---|---|
//! | top 1, top 2, top 3, top 4 | min, max, min, max | min, min, max, max | max |
//! | top side 1, 2, 3, 4 | middle, max, middle, min | min, middle, max, middle | max |
//! | top center | middle | middle | max |
//! | middle …, center | as top | as top | middle |
//! | bottom … | as top | as top | min |

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::markers::{
    FusionBounds, FusionSetupPlacement, FusionStockOffsets, MarkedStock, StockPlacement, TreeFixture,
    TreeJointKind, TreeMachine,
};
use super::naming::{fusion_key, model_name};
use super::placement::{Attach, Composed, Provenance, fusion_placement};
use openspindle_domain::geometry::rotation::{Frame3, SEAT_TOLERANCE, point_text, round_nm};
use openspindle_domain::machines::catalog::{definition_of_assembly, definition_of_machine};
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::models::composition::assembly::USE_LIMIT;
use openspindle_domain::models::composition::resolve::AXIS_TOLERANCE;
use openspindle_domain::models::composition::{
    self, Assembly, Category, Constraint, Entity, GeometryRef, JointMotion, JointState, Model, ModelSource,
    Node, NodeId, NodePath, NodeRef, Occurrence, OccurrenceSource, OwnRef, Point, PositionBasis, Relation,
    Resolved, resolve,
};
use openspindle_domain::models::library::{definition_models, is_definition_model};
use openspindle_domain::models::model::{BoundingBox, bounds_in, points_bounds};
use openspindle_domain::primitives::{Point3, new_id};
use openspindle_domain::setup::composition::{AssemblyModels, same_frame, work_origin};
use openspindle_domain::setup::machine::on_machine_model;
use openspindle_domain::setup::setup::{
    MIN_CORNER, ProgramAssembly, Setup, held_size, part_occurrence, with_stock,
};
use openspindle_nc::numbers::format_millimetres;
use openspindle_nc::numbers::{fixed, parse_number};

/// The key of Autodesk Fusion's names of points (`Alias::importer`): the Fusion importer's.
pub const FUSION_ALIAS: &str = "fusion";

/// What Fusion's machine models call the table attach point: a point of the machine's model has
/// it as its Fusion name.
pub const FUSION_TABLE_ORIGIN: &str = "O";

/// How close two points must be to be the same, mm: a micrometre.
const SAME_POINT: f64 = 0.001;

fn millimetres(value: f64) -> String {
    format_millimetres(parse_number(&fixed(value, 3)) + 0.0)
}

/// What placing a Fusion setup on a setup says: kept with the setup's notice, so placing it again
/// replaces it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FusionNotice {
    /// No machine model has the name of Fusion's machine, so the setup stays on its machine.
    NoMachine { name: String, machine: String },
    /// No model has the name the program gives one of its fixtures.
    NoFixture { name: String },
    /// The model of that name draws nothing.
    NoModel { name: String },
    /// The model has no part of a name the program's has.
    NoPart { fixture: String, part: String },
    /// The setup holds no more models.
    SetupFull { name: String },
    /// A grounded model stays where it is.
    Locked { name: String },
    /// A fixture the program stands on its side stays where the setup has it.
    OnItsSide { name: String },
    /// Nothing places the program's WCS, so a fixture stays where the setup has it.
    Unplaced { name: String },
    /// The program's axes would be turned on the bed by the fixture it would be placed by
    /// (degrees about Z where it is upright).
    Turned { name: String, degrees: Option<f64> },
    /// Part Position is on but does not place the setup, and why.
    PartPosition { missing: Vec<String> },
    /// A check of Fusion's placement fails, by how much (mm).
    Check { label: String, off: f64 },
    /// The WCS origin Fusion names, a point of the stock's box, is not the program's zero.
    WcsOrigin { box_point: String },
    /// What the composition cannot place.
    Problem { text: String },
}

impl FusionNotice {
    /// What it says.
    pub fn message(&self) -> String {
        match self {
            Self::NoMachine { name, machine } => format!(
                "The program is for the machine {name}, but no model has that name, so the setup stays on {machine}."
            ),
            Self::NoFixture { name } => format!(
                "{name} holds the program's stock, but no model has that name, so the setup does not have it."
            ),
            Self::NoModel { name } => {
                format!(
                    "{name} holds the program's stock, but it has no 3D model, so the setup does not have it."
                )
            }
            Self::NoPart { fixture, part } => {
                format!("{fixture} has no model \"{part}\", so the program's place for it is not used.")
            }
            Self::SetupFull { name } => {
                format!("The setup holds no more models, so it does not have {name}.")
            }
            Self::Locked { name } => {
                format!("{name} is grounded, so it stays where it is, not where the program has it.")
            }
            Self::OnItsSide { name } => {
                format!("{name} stands on its side in the program, so it stays where the setup has it.")
            }
            Self::Unplaced { name } => {
                format!(
                    "The program does not say where its stock is, so {name} stays where the setup has it."
                )
            }
            Self::Turned { name, degrees } => format!(
                "The program's axes are turned on the bed{} by {name}, but the machine moves along its own, so the setup is not placed by it.",
                degrees.map_or_else(String::new, |degrees| format!(" {}°", millimetres(degrees)))
            ),
            Self::PartPosition { missing } => {
                format!("Fusion's part position does not place the setup: {}", missing.join(" "))
            }
            Self::Check { label, off } => {
                format!("Fusion's placement fails a check: {label}; off by {} mm.", millimetres(*off))
            }
            Self::WcsOrigin { box_point } => format!(
                "Fusion's WCS origin, the stock's {box_point}, is not where the program's zero is on the stock, so the work origin is kept where the program's zero is."
            ),
            Self::Problem { text } => format!("Fusion's setup: {text}"),
        }
    }
}

/// A Fusion box point ("top 3", "bottom side 1", "center", any case) of `bounds`; None for a name
/// Fusion does not have. Fusion's own vocabulary for its stock and part boxes: along each WCS
/// axis it names the min (-1), the middle (0) or the max (1).
pub fn fusion_box_point(name: &str, bounds: &BoundingBox) -> Option<Point3> {
    let words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (level, rest) = match words.as_slice() {
        ["center"] => return Some(sided(bounds, [0; 3])),
        [level, rest @ ..] => (*level, rest),
        [] => return None,
    };
    let z = match level {
        "top" => 1,
        "middle" => 0,
        "bottom" => -1,
        _ => return None,
    };
    let (x, y) = match rest {
        ["center"] => (0, 0),
        ["1"] => (-1, -1),
        ["2"] => (1, -1),
        ["3"] => (-1, 1),
        ["4"] => (1, 1),
        ["side", "1"] => (0, -1),
        ["side", "2"] => (1, 0),
        ["side", "3"] => (0, 1),
        ["side", "4"] => (-1, 0),
        _ => return None,
    };
    Some(sided(bounds, [x, y, z]))
}

/// The point of `bounds` at each axis's min (-1), middle (0) or max (1).
fn sided(bounds: &BoundingBox, sides: [i8; 3]) -> Point3 {
    [0, 1, 2].map(|axis| match sides[axis] {
        -1 => bounds.min[axis],
        1 => bounds.max[axis],
        _ => (bounds.min[axis] + bounds.max[axis]) / 2.0,
    })
}

/// A box of a marker as the composition has boxes.
fn model_bounds(bounds: &FusionBounds) -> BoundingBox {
    BoundingBox { min: bounds.lower, max: bounds.upper }
}

/// A box of the composition as a marker's.
fn fusion_bounds(bounds: &BoundingBox) -> FusionBounds {
    FusionBounds { lower: bounds.min, upper: bounds.max }
}

fn same(a: Point3, b: Point3) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= SAME_POINT)
}

/// What a relative box adds to the part's box below and above it along each axis: the sides, top
/// and bottom ("Add stock to sides and top-bottom"), or one for each side ("Add stock to all
/// sides", front taken as the low side of its axis and back as the high, as Fusion's names have
/// it). None for a stock that is not relative to the part.
pub fn relative_stock(fusion: &FusionSetupPlacement) -> Option<(Point3, Point3)> {
    let mode = fusion.stock.mode.as_deref().map(str::to_lowercase).unwrap_or_default();
    let offsets: &FusionStockOffsets = fusion.stock.offsets.as_ref().filter(|_| mode == "default")?;
    let value = |length: Option<f64>| length.unwrap_or(0.0);
    let per_side =
        [offsets.x_front, offsets.x_back, offsets.y_front, offsets.y_back, offsets.z_front, offsets.z_back];
    if offsets.mode.as_deref() != Some("simple") && per_side.iter().any(Option::is_some) {
        return Some((
            [value(offsets.x_front), value(offsets.y_front), value(offsets.z_front)],
            [value(offsets.x_back), value(offsets.y_back), value(offsets.z_back)],
        ));
    }
    let sides = value(offsets.sides);
    Some(([sides, sides, value(offsets.bottom)], [sides, sides, value(offsets.top)]))
}

/// The WCS's Origin (of the occurrence `wcs`).
fn in_wcs_origin(wcs: &NodeId) -> GeometryRef {
    GeometryRef::new(&NodeRef::root(wcs), Entity::Origin)
}

/// An occurrence placed in the WCS (the occurrence `wcs`) at `offset`, by its Origin.
fn in_wcs(wcs: &NodeId, offset: Frame3) -> Relation {
    Relation::Joint { to: in_wcs_origin(wcs), origin: OwnRef::default(), offset }
}

/// How far a frame is turned about Z, degrees, −180 to 180.
fn turn_about_z(frame: &Frame3) -> f64 {
    frame.x[1].atan2(frame.x[0]).to_degrees() + 0.0
}

/// A fixture of a program the setup holds: the program's tree of it, the setup's occurrence of it (its
/// id) and the model it is of.
#[derive(Debug, Clone, PartialEq)]
struct Held<'a> {
    tree: &'a TreeFixture,
    id: NodeId,
    model: Model,
}

/// The child of a node a Fusion name names (`fusion_key`); None where it has none, or two.
fn child_named<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let key = fusion_key(name);
    let mut found = node.children.iter().filter(|child| fusion_key(&child.name) == key);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The node of a model an occurrence of the program's fixture is, by the names of the occurrences
/// from the fixture down to it (each the child of that name of the one before); Err with the
/// first name that leads nowhere.
fn model_path<'a>(model: &Model, tree: &'a TreeFixture, path: &'a [String]) -> Result<NodePath, &'a str> {
    let mut node = &model.root;
    let mut found = NodePath::root();
    for depth in 1..=path.len() {
        let Some(step) = tree.node(&path[..depth]) else { return Err(&path[depth - 1]) };
        let child = child_named(node, &step.name).ok_or(step.name.as_str())?;
        found = found.child(&child.id);
        node = child;
    }
    Ok(found)
}

/// Whether a model draws anything.
fn draws(node: &Node) -> bool {
    node.mesh.is_some() || node.children.iter().any(draws)
}

/// `member` with its parts where the program's setup has them (each occurrence's frame in its
/// parent, by the part of that name) and its joints where Fusion has them as the model has them:
/// the same kind of joint between the part and its parent, along or about the same axis, and the
/// part where the model mounts it at Fusion's 0, which then places it by its value, not by a pose.
/// A notice for each part the model has none of that is shown (a hidden one was never sent).
fn as_in_tree(member: &mut Occurrence, model: &Model, tree: &TreeFixture) -> Vec<FusionNotice> {
    let mut missing = BTreeSet::new();
    member.transform_overrides.clear();
    member.joints.clear();
    for node in &tree.nodes {
        match model_path(model, tree, &node.path) {
            Ok(path) => {
                log::debug!(
                    "Fusion fixture {}: part \"{}\" is {path} of {}; its frame in its parent {}",
                    tree.id,
                    node.path.join("/"),
                    model.name,
                    node.frame
                );
                member.transform_overrides.insert(path, node.frame);
            }
            Err(name) if node.visible => {
                missing.insert(name.to_owned());
            }
            Err(_) => {}
        }
    }
    for joint in &tree.joints {
        let (Some(value), Some(axis), Some((_, parent))) =
            (joint.value, joint.axis_one, joint.one.split_last())
        else {
            continue;
        };
        let (Some(node), Ok(path)) = (tree.node(&joint.one), model_path(model, tree, &joint.one)) else {
            continue;
        };
        if joint.two != parent {
            continue;
        }
        let Some(part) = model.root.at(&path) else { continue };
        let own = match (joint.kind, part.joint) {
            (TreeJointKind::Prismatic, JointMotion::Slider { axis, .. })
            | (TreeJointKind::Revolute, JointMotion::Revolute { axis, .. }) => axis,
            _ => continue,
        };
        // Fusion's part at its joint's 0: where it is, its joint undone.
        let zero = node.frame.compose(&part.joint.frame(-value));
        let near =
            |a: Point3, b: Point3, within: f64| (0..3).all(|index| (a[index] - b[index]).abs() <= within);
        let same = near(own, axis, AXIS_TOLERANCE)
            && near(zero.origin, part.transform.origin, SEAT_TOLERANCE)
            && [(zero.x, part.transform.x), (zero.y, part.transform.y), (zero.z, part.transform.z)]
                .into_iter()
                .all(|(a, b)| near(a, b, AXIS_TOLERANCE));
        log::debug!(
            "Fusion fixture {}: joint \"{}\" at {value} on {path}: {}",
            tree.id,
            joint.name,
            if same {
                "the model's, as Fusion has it"
            } else {
                "not the model's as Fusion has it, so the part stays posed"
            }
        );
        if same {
            member.transform_overrides.remove(&path);
            member.joints.insert(path, JointState::Value { value });
        }
    }
    missing.into_iter().map(|part| FusionNotice::NoPart { fixture: model.name.clone(), part }).collect()
}

/// The setup on the machine model of the name of Fusion's machine (`fusion_key`): the user's own
/// among `models` first, else a machine definition's. Where no machine model has that name, the
/// setup stays on its machine, which the notice says.
fn on_fusion_machine(
    setup: &Assembly,
    machine: Option<&TreeMachine>,
    models: &[Model],
) -> (Assembly, Option<FusionNotice>) {
    let Some(machine) = machine else { return (setup.clone(), None) };
    let key = fusion_key(&machine.name);
    let named =
        |model: &&Model| model.categories.contains(&Category::Machine) && fusion_key(&model.name) == key;
    let own = models.iter().filter(|model| !is_definition_model(&model.id)).find(named);
    match own.or_else(|| definition_models().iter().find(named)) {
        Some(model) => (on_machine_model(setup, model), None),
        None => {
            let name = model_name(&machine.name).to_owned();
            (setup.clone(), Some(FusionNotice::NoMachine { name, machine: setup.machine.name.clone() }))
        }
    }
}

/// The setup with a program's fixtures (`fixtures`, its tree markers'): each the model of its name
/// among `models` and the machine definitions' (`fusion_key`), not a machine; the setup's occurrence of it where it has
/// one not yet taken, else a new one in the WCS where the program has it; enabled, its
/// parts and joints where the program has them. Notices say which the setup could not have, and
/// why.
fn with_program_fixtures<'a>(
    wcs: &NodeId,
    setup: &Assembly,
    fixtures: &'a [TreeFixture],
    models: &[Model],
) -> (Assembly, Vec<Held<'a>>, Vec<FusionNotice>) {
    let mut notices = Vec::new();
    let mut next = setup.clone();
    let mut held: Vec<Held> = Vec::new();
    for tree in fixtures {
        let name = model_name(tree.name());
        let key = fusion_key(tree.name());
        log::debug!("Fusion fixture {} (\"{name}\"): frame in the WCS {}", tree.id, tree.frame);
        let found = models
            .iter()
            .chain(definition_models())
            .filter(|model| !model.categories.contains(&Category::Machine))
            .find(|model| fusion_key(&model.name) == key);
        let Some(model) = found else {
            notices.push(FusionNotice::NoFixture { name: name.to_owned() });
            continue;
        };
        if !draws(&model.root) {
            notices.push(FusionNotice::NoModel { name: model.name.clone() });
            continue;
        }
        let of_model =
            |member: &&Occurrence| matches!(&member.model, OccurrenceSource::Model { id } if *id == model.id);
        let own = next
            .occurrences()
            .into_iter()
            .filter(of_model)
            .find(|member| !held.iter().any(|other| other.id == member.id))
            .map(|member| member.id.clone());
        let id = match own {
            Some(id) => id,
            None if next.occurrences().len() >= USE_LIMIT => {
                notices.push(FusionNotice::SetupFull { name: model.name.clone() });
                continue;
            }
            None => {
                let id = NodeId::new(&new_id());
                let relation = in_wcs(wcs, tree.frame);
                let member = Occurrence::new(
                    id.as_str(),
                    &model.name,
                    OccurrenceSource::Model { id: model.id.clone() },
                    Some(relation),
                );
                next.occurrences.push(member);
                id
            }
        };
        log::debug!("Fusion fixture {name}: the model {} ({}), the setup's {id}", model.name, model.id);
        if let Some(member) = next.find_mut(&id) {
            member.suppressed = false;
            if !member.grounded {
                notices.extend(as_in_tree(member, model, tree));
            }
        }
        held.push(Held { tree, id, model: model.clone() });
    }
    (next, held, notices)
}

/// The setup with the program's occurrences in its WCS (`fusion`'s tree): the stock by its box, sized
/// from the part's box where its stock is relative to it; the part (`part`, the model of the
/// design its part occurrence places, where that occurrence has it in the WCS, else the setup's model box); and each fixture it holds of the
/// program (`held`) at its frame, but the one the WCS is placed by (`anchor`) and those grounded,
/// which stay where the setup has them. The WCS on the table's origin, until it is connected.
fn program_setup(
    kit: &MachineDefinition,
    wcs_id: &NodeId,
    setup: &Assembly,
    fusion: &FusionSetupPlacement,
    held: &[Held],
    anchor: Option<&NodeId>,
    part_model: Option<&Model>,
) -> Assembly {
    // Where the program had the design in its work coordinates, as the part occurrence placed it.
    let design_at = setup
        .part_occurrence()
        .filter(|member| {
            part_model.is_some_and(|model| member.model == OccurrenceSource::Model { id: model.id.clone() })
        })
        .and_then(|member| match &member.relation {
            Some(Relation::Joint { to: on, offset, .. }) if *on == in_wcs_origin(wcs_id) => Some(*offset),
            _ => None,
        })
        .unwrap_or(Frame3::IDENTITY);
    let mut next = setup.clone();
    if let Some(wcs) = next.find_mut(wcs_id) {
        wcs.relation = Some(Relation::Joint {
            to: GeometryRef::new(&kit.table(), Entity::Origin),
            origin: OwnRef::default(),
            offset: Frame3::IDENTITY,
        });
    }
    let program_part = match (part_model, fusion.model_box) {
        (Some(model), _) => Some(part_occurrence(
            "Part",
            OccurrenceSource::Model { id: model.id.clone() },
            in_wcs(wcs_id, design_at),
        )),
        (None, Some(bounds)) => {
            let size = [0, 1, 2].map(|axis| bounds.upper[axis] - bounds.lower[axis]);
            Some(part_occurrence(
                "Part",
                OccurrenceSource::FixedBox { size },
                in_wcs(wcs_id, Frame3::at(bounds.lower)),
            ))
        }
        (None, None) => None,
    };
    let held_part = setup.part.clone();
    match (program_part, held_part.as_ref().and_then(|id| next.find_mut(id))) {
        // The part's occurrence keeps its id, its name (its model's) and its flags.
        (Some(part), Some(slot)) => {
            *slot = Occurrence {
                id: slot.id.clone(),
                name: slot.name.clone(),
                grounded: slot.grounded,
                suppressed: slot.suppressed,
                ..part
            }
        }
        (Some(part), None) => {
            next.part = Some(part.id.clone());
            next.occurrences.push(part);
        }
        (None, _) => {}
    }
    let part_node = next.part.as_ref().map(NodeRef::root);
    let stock_member = setup.stock.as_ref().and_then(|id| next.find_mut(id));
    if let (Some(stock), Some(member)) = (&fusion.tree.stock, stock_member) {
        // The stock's model is the program's stock (`with_program_setup`): it is placed here.
        member.relation = Some(in_wcs(wcs_id, Frame3::at(stock.bounds.lower)));
        member.position_basis = PositionBasis::Nominal;
        if let (Some((low, _)), Some(_), Some(part)) = (relative_stock(fusion), fusion.model_box, part_node) {
            // By the corner of the part's box in the WCS (its model's, which may be a STEP
            // model's exact body, where the design is), else the box from its own corner (a plain
            // box): in the part's frame.
            let (corner, part_at) = match part_model {
                Some(model) => {
                    (model.root.bounds().map(|bounds| bounds_in(&bounds, &design_at).min), design_at)
                }
                None => (Some([0.0; 3]), Frame3::IDENTITY),
            };
            if let Some(corner) = corner {
                let in_wcs = Frame3::at([0, 1, 2].map(|axis| corner[axis] - low[axis]));
                member.relation = Some(Relation::Joint {
                    to: GeometryRef::new(&part, Entity::Origin),
                    origin: OwnRef::default(),
                    offset: part_at.inverse().compose(&in_wcs),
                });
            }
        }
    }
    for fixture in held.iter().filter(|fixture| Some(&fixture.id) != anchor) {
        let Some(member) = next.find_mut(&fixture.id) else { continue };
        if member.grounded {
            continue;
        }
        member.relation = Some(in_wcs(wcs_id, fixture.tree.frame));
        member.position_basis = PositionBasis::Nominal;
    }
    next
}

/// The point of a machine's model Fusion calls `O`: its node, the point and Fusion's point from it.
fn table_origin_point(model: &Model) -> Option<(NodePath, &Point, &composition::Alias)> {
    model.root.nodes().into_iter().find_map(|(path, node)| {
        node.points.iter().find_map(|point| {
            let alias = point.alias(FUSION_ALIAS).filter(|alias| alias.name == FUSION_TABLE_ORIGIN)?;
            Some((path.clone(), point, alias))
        })
    })
}

/// The box of the setup's fixtures in the WCS, each its model as its occurrence has it at the frame
/// Fusion sent it in; Err says which fixture has no box. None for a setup without fixtures.
fn fixtures_box(
    resolved: &Resolved,
    fusion: &FusionSetupPlacement,
    held: &[Held],
) -> Option<Result<FusionBounds, String>> {
    let fixtures = &fusion.tree.fixtures;
    if fixtures.is_empty() {
        return None;
    }
    let mut corners = Vec::new();
    for fixture in fixtures {
        let Some(id) = held.iter().find(|item| std::ptr::eq(item.tree, fixture)).map(|item| &item.id) else {
            return Some(Err(format!("No model is named as {}, so its box is unknown.", fixture.name())));
        };
        let bounds = resolved.node(&NodeRef::root(id)).ok().and_then(|node| node.bounding_box);
        let Some(bounds) = bounds else {
            return Some(Err(format!("{} has no box, so the fixture box is unknown.", fixture.name())));
        };
        let placed = bounds_in(&bounds, &fixture.frame);
        corners.extend([placed.min, placed.max]);
    }
    Some(Ok(fusion_bounds(&points_bounds(&corners))))
}

/// Part Position's part attach point in the WCS: the box point the setup names of the box its
/// type names (the stock's, the model's, the fixtures', the model's where the setup has no
/// fixture, as Fusion's help says), or the selected point; Err says what is missing.
fn attach_point(
    fusion: &FusionSetupPlacement,
    fixture_box: Option<&Result<FusionBounds, String>>,
) -> Result<Attach, String> {
    let part = &fusion.part_position;
    let kind = part.attach_mode.as_deref().ok_or("The program does not say the part attach point's type.")?;
    if kind == "point" {
        return match &part.point {
            Some(picked) => Ok(Attach { on: None, point: picked.point }),
            None => Err(
                "The program gives no selected part attach point: post it again with OpenSpindle's add-in."
                    .to_owned(),
            ),
        };
    }
    let chosen = match kind {
        "stockPoint" => fusion.tree.stock.as_ref().map(|stock| (stock.bounds, "the stock box")),
        "modelPoint" => fusion.model_box.map(|bounds| (bounds, "the model box")),
        "fixturePoint" => match fixture_box {
            Some(Ok(bounds)) => Some((*bounds, "the fixture box")),
            None => fusion.model_box.map(|bounds| {
                (bounds, "the model box, as Fusion takes it for a fixture box point without fixtures")
            }),
            Some(Err(_)) => None,
        },
        other => {
            return Err(format!(
                "Fusion's part attach point type \"{other}\" is not one Fusion's help names."
            ));
        }
    };
    let (bounds, which) = chosen.ok_or_else(|| {
        format!(
            "The program gives no box for the part attach point's type \"{kind}\": post it again with OpenSpindle's post."
        )
    })?;
    let name = part
        .attach_box_point
        .as_deref()
        .ok_or("The program does not say the part attach point's box point.")?;
    let point = fusion_box_point(name, &model_bounds(&bounds))
        .ok_or_else(|| format!("Fusion has no box point \"{name}\"."))?;
    Ok(Attach { on: Some((bounds, which)), point })
}

/// The machine's point Fusion calls `O`: where it is in the table's coordinates, the point of the
/// machine occurrence it is, its node's axes there, Fusion's point from it in its node's axes, and where
/// that came from.
#[derive(Debug, Clone, PartialEq)]
struct TableOrigin {
    at: Point3,
    on: GeometryRef,
    axes: Frame3,
    alias: Point3,
    from: Provenance,
}

/// What the program's composition (`setup`, resolved) gives Part Position: whether Fusion's
/// machine is the setup's, the machine's point Fusion calls `O`, the fixtures' box in the WCS and
/// the part attach point.
fn composed(
    kit: &MachineDefinition,
    setup: &Assembly,
    models: &dyn ModelSource,
    resolved: &Resolved,
    fusion: &FusionSetupPlacement,
    held: &[Held],
) -> (Composed, Option<TableOrigin>) {
    let machine_id = match &setup.machine.model {
        OccurrenceSource::Model { id } => id.as_str(),
        _ => "",
    };
    let model = models.model(machine_id);
    let machine = match (&fusion.tree.machine, model) {
        (_, None) => Err("The setup has no machine.".to_owned()),
        (None, Some(_)) => Ok(()),
        (Some(fusion_machine), Some(model)) => match definition_of_machine(&fusion_machine.name) {
            // The setup's machine model is the definition's own or the user's copy of it.
            Some(definition) if definition.machine.id == kit.machine.id => Ok(()),
            _ => Err(format!(
                "Fusion's machine {} is not the setup's {}, so its table attach point is not this machine's.",
                fusion_machine.name, model.name
            )),
        },
    };
    let table_origin = model
        .and_then(|model| Some((model, table_origin_point(model)?)))
        .ok_or_else(|| {
            format!("The setup's machine has no point for Fusion's table point {FUSION_TABLE_ORIGIN}.")
        })
        .and_then(|(model, (path, point, alias))| {
            let node = NodeRef::new(&setup.machine.id, path.clone());
            let in_table = resolved.frame_in(&node, &kit.table()).map_err(|problem| problem.to_string())?;
            let at = in_table.apply([0, 1, 2].map(|axis| point.position[axis] + alias.offset[axis]));
            let name = model.root.at(&path).map_or_else(|| model.name.clone(), |node| node.name.clone());
            let point_name = format!(
                "{} at {}, Fusion's {FUSION_TABLE_ORIGIN} {} from it",
                point.id,
                point_text(in_table.apply(point.position)),
                point_text(alias.offset)
            );
            Ok(TableOrigin {
                at,
                on: GeometryRef::new(&node, Entity::point(&point.id)),
                axes: in_table.axes(),
                alias: alias.offset,
                from: Provenance::Bed { bed: name, point: point_name },
            })
        });
    let fixture_box = fixtures_box(resolved, fusion, held);
    let attach = attach_point(fusion, fixture_box.as_ref());
    let composed = Composed {
        table_origin: table_origin
            .as_ref()
            .map(|origin| (origin.at, origin.from.clone()))
            .map_err(Clone::clone),
        machine,
        fixture_box,
        attach,
    };
    (composed, table_origin.ok())
}

/// The WCS placed by Part Position: its part attach point (`attach`, in the WCS) on the table
/// attach point, the machine's `O` (`origin`) plus Fusion's table attach point (`table`) and the
/// distances along the table's axes, its axes the table's; as sure as Fusion's numbers are:
/// Uncertain.
fn part_position_wcs(
    wcs: &mut Occurrence,
    origin: &TableOrigin,
    table: Point3,
    distances: Point3,
    attach: Point3,
) {
    let along_table = [0, 1, 2].map(|axis| table[axis] + distances[axis] - attach[axis]);
    let along_node = origin.axes.unturn(along_table);
    let offset = [0, 1, 2].map(|axis| origin.alias[axis] + along_node[axis]);
    // The offset undoes the turn of `O`'s node.
    let turn = origin.axes.inverse();
    wcs.relation = Some(Relation::Joint {
        to: origin.on.clone(),
        origin: OwnRef::default(),
        offset: turn.with_origin(offset),
    });
    wcs.position_basis = PositionBasis::Estimated;
}

/// How the program's WCS is connected to the machine.
#[derive(Debug, Clone, PartialEq)]
enum Connection {
    /// By Part Position, on the table attach point.
    PartPosition,
    /// By the program's fixture the setup has seated on the machine (its occurrence).
    Seated(NodeId),
}

/// Whether an occurrence is seated on the machine, the occurrence `machine`, by its pins: mated with pins in
/// holes of the machine's.
fn seated(member: &Occurrence, machine: &NodeId) -> bool {
    matches!(&member.relation, Some(Relation::Constrained { constraints, .. })
        if constraints.iter().any(|constraint| matches!(constraint, Constraint::Concentric { other, .. } if other.occurrence == *machine)))
}

/// The top, in the coordinates of the table (`table`), of what carries a box there (`over`, in
/// the table's coordinates): the node Fusion's `O` is on, and every board on the machine the tool
/// may cut whose box is under it (an MDF bed, a wasteboard).
fn carrying_top(
    setup: &Assembly,
    (resolved, table): (&Resolved, &NodeRef),
    over: &BoundingBox,
    floor: Option<&TableOrigin>,
) -> Option<f64> {
    let in_table = |node: &NodeRef| resolved.bounds_in(node, table).ok();
    let floor = floor.and_then(|origin| in_table(&origin.on.node_ref())).map(|bounds| bounds.max[2]);
    let boards = setup
        .occurrences()
        .into_iter()
        .filter(|member| member.machinable && !member.suppressed)
        .filter(|member| setup.stock.as_ref() != Some(&member.id) && setup.part.as_ref() != Some(&member.id))
        .filter_map(|member| in_table(&NodeRef::root(&member.id)))
        .filter(|bounds| {
            bounds.min[0] < over.max[0]
                && over.min[0] < bounds.max[0]
                && bounds.min[1] < over.max[1]
                && over.min[1] < bounds.max[1]
        })
        .map(|bounds| bounds.max[2]);
    floor.into_iter().chain(boards).reduce(f64::max)
}

/// A setup as a Fusion setup sets it up, what to say, and the models of the project's it now uses
/// that it did not (fixtures found in the library). The occurrences it places say where it put them
/// (`Occurrence::imported`).
#[derive(Debug, Clone, PartialEq)]
pub struct FusionPlaced {
    pub assembly: Assembly,
    pub notices: Vec<FusionNotice>,
    pub models: Vec<Model>,
}

/// The setup with its program's Fusion setup (`fusion`, of the program's markers `marked`) set up
/// on it: on the machine model Fusion's machine names (`on_fusion_machine`), the program's fixtures
/// (`with_program_fixtures`), and its stock, its part and its
/// fixtures placed in its WCS as Fusion has them (`program_setup`; the part the project's,
/// `part`, where the setup places it), the WCS connected to the machine by Part Position where it
/// places the setup, else by a fixture of the program the setup has seated on the machine by its
/// pins, the other fixtures then going on the table where that puts them; else not: the stock then
/// goes where its markers put it (`with_marked_placement`) and the
/// program's fixtures stay where the setup has them, which a notice says. A grounded occurrence stays where
/// it is (and a grounded fixture can place the WCS); a work origin the machine keeps stays; a stock
/// measured where it still is stays measured. `models` are the models fixtures are found among:
/// the project's and the library's. A setup without stock stays as it is.
pub fn with_fusion_program(
    setup: &Assembly,
    marked: &MarkedStock,
    fusion: &FusionSetupPlacement,
    models: &[Model],
    part: Option<&str>,
) -> FusionPlaced {
    let (setup, machine_notice) = on_fusion_machine(setup, fusion.tree.machine.as_ref(), models);
    let setup = &setup;
    let unchanged = || FusionPlaced {
        assembly: setup.clone(),
        notices: machine_notice.iter().cloned().collect(),
        models: Vec::new(),
    };
    let Some(stock_before) = setup.stock_occurrence().cloned() else { return unchanged() };
    let stock_id = stock_before.id.clone();
    let Some(wcs_id) = setup.wcs.clone() else { return unchanged() };
    let source = AssemblyModels(models);
    let Some(kit) = definition_of_assembly(setup, &source) else { return unchanged() };
    let table = kit.table();
    let tree = &fusion.tree;
    let (next, held, mut notices) = with_program_fixtures(&wcs_id, setup, &tree.fixtures, models);
    notices.splice(0..0, machine_notice);
    let problems_before = resolve(&next, &source).problems().to_vec();

    // Where Part Position puts the WCS, with every value it is worked out of.
    let part = part.and_then(|id| models.iter().find(|model| model.id == id));
    let mut composition = program_setup(kit, &wcs_id, &next, fusion, &held, None, part);
    let resolved = resolve(&composition, &source);
    let (composed, origin) = composed(kit, &composition, &source, &resolved, fusion, &held);
    let mut record = fusion_placement(fusion, &composed);
    let part_position = tree.part_position.as_ref();
    let mut connection = None;
    if record.missing.is_empty()
        && let (Some(origin), Some(table), Some(distances), Ok(attach)) = (
            &origin,
            part_position.and_then(|position| position.table),
            part_position.and_then(|position| position.distances),
            &composed.attach,
        )
        && let Some(wcs) = composition.find_mut(&wcs_id)
    {
        part_position_wcs(wcs, origin, table, distances, attach.point);
        connection = Some(Connection::PartPosition);
    } else if part_position.and_then(|position| position.enabled) == Some(true) {
        notices.push(FusionNotice::PartPosition { missing: record.missing.clone() });
    }

    // Else by a fixture of the program seated on the machine by its pins.
    if connection.is_none() {
        let on_machine =
            |fixture: &&Held| next.find(&fixture.id).is_some_and(|member| seated(member, &next.machine.id));
        for fixture in held.iter().filter(on_machine) {
            let name = fixture.model.name.clone();
            let mut seated = program_setup(kit, &wcs_id, &next, fusion, &held, Some(&fixture.id), part);
            let Some(wcs) = seated.find_mut(&wcs_id) else { continue };
            let on = GeometryRef::new(&NodeRef::root(&fixture.id), Entity::Origin);
            wcs.relation = Some(Relation::Joint {
                to: on,
                origin: OwnRef::default(),
                offset: fixture.tree.frame.inverse(),
            });
            wcs.position_basis = PositionBasis::Nominal;
            let resolved = resolve(&seated, &source);
            let Ok(frame) = resolved.wcs().and_then(|wcs| resolved.frame_in(&wcs, &table)) else { continue };
            if !frame.snapped().is_unturned() {
                let upright = (frame.z[2] - 1.0).abs() <= 1e-6;
                let degrees = upright.then(|| turn_about_z(&frame));
                log::debug!("Fusion fixtures: not placed by {name}: the WCS on the bed {frame}");
                notices.push(FusionNotice::Turned { name, degrees });
                continue;
            }
            log::debug!("Fusion fixtures: placed by {name} ({}): the WCS on the bed {frame}", fixture.id);
            composition = seated;
            connection = Some(Connection::Seated(fixture.id.clone()));
            break;
        }
    }
    let anchor = match &connection {
        Some(Connection::Seated(id)) => Some(id.clone()),
        _ => None,
    };
    let mut result = match &connection {
        Some(_) => composition.clone(),
        None => {
            log::debug!(
                "Fusion fixtures: Part Position does not place the setup and no fixture of the program is seated on the machine, so its fixtures stay where the setup has them"
            );
            with_marked_placement(&next, &marked.placement, &source)
        }
    };
    // A fixture stands on the table: placed, it stays there wherever the machine's work offset
    // has the WCS.
    if connection.is_some() {
        let placed = resolve(&result, &source);
        for fixture in held.iter().filter(|fixture| anchor.as_ref() != Some(&fixture.id)) {
            let frame = placed.frame_in(&NodeRef::root(&fixture.id), &table);
            if let (Ok(frame), Some(member)) = (frame, result.find_mut(&fixture.id))
                && !member.grounded
            {
                member.relation = Some(Relation::Joint {
                    to: GeometryRef::new(&table, Entity::Origin),
                    origin: OwnRef::default(),
                    offset: frame,
                });
            }
        }
    }
    // Where the program's setup puts the work origin, which a probed one is checked against.
    if connection.is_some()
        && let Some(wcs) = result.find_mut(&wcs_id)
    {
        wcs.imported = wcs.relation.clone();
    }
    let after = resolve(&result, &source);
    for fixture in &held {
        let Some(member) = next.find(&fixture.id) else { continue };
        let name = member.name.clone();
        match (
            anchor.as_ref() == Some(&fixture.id),
            member.grounded,
            &connection,
            after.frame_in(&NodeRef::root(&fixture.id), &table),
        ) {
            (true, ..) => {}
            (false, true, ..) => notices.push(FusionNotice::Locked { name }),
            (false, false, None, _) => notices.push(FusionNotice::Unplaced { name }),
            (false, false, Some(_), Ok(frame)) if (frame.z[2] - 1.0).abs() > 1e-6 => {
                notices.push(FusionNotice::OnItsSide { name });
                if let Some(slot) = result.find_mut(&fixture.id)
                    && let Some(kept) = next.find(&fixture.id)
                {
                    *slot = kept.clone();
                }
            }
            (false, false, Some(_), Ok(frame)) => {
                log::debug!("Fusion fixture {name}: its frame on the bed {frame}")
            }
            // The composition says why it cannot place it (a notice of its problems).
            (false, false, Some(_), Err(_)) => {}
        }
    }
    let after = resolve(&result, &source);
    for problem in after.problems().iter().filter(|problem| !problems_before.contains(problem)) {
        notices.push(FusionNotice::Problem { text: problem.to_string() });
    }

    // Where Fusion's placement put the WCS, and whether what it placed is on the bed.
    let wcs_origin =
        (connection == Some(Connection::PartPosition)).then(|| work_origin(&after, &table).ok()).flatten();
    let stock_box =
        after.stock().and_then(|stock| after.bounds_in(&stock, &table)).ok().filter(|_| wcs_origin.is_some());
    let fixtures_box = (connection == Some(Connection::PartPosition))
        .then(|| {
            held.iter()
                .filter_map(|fixture| after.bounds_in(&NodeRef::root(&fixture.id), &table).ok())
                .reduce(|a, b| points_bounds(&[a.min, a.max, b.min, b.max]))
        })
        .flatten();
    let floor = origin.as_ref();
    record.placed(
        wcs_origin,
        stock_box.map(|bounds| (bounds.min[2], carrying_top(&result, (&after, &table), &bounds, floor))),
        fixtures_box.map(|bounds| (bounds.min[2], carrying_top(&result, (&after, &table), &bounds, floor))),
    );
    for check in record.failed() {
        notices.push(FusionNotice::Check { label: check.label.clone(), off: check.delta.unwrap_or(0.0) });
    }

    // What the user set stays: a stock measured where it is. The program's placement of the work
    // origin is the update's.
    let (before, end) = (resolve(setup, &source), resolve(&result, &source));
    if matches!(stock_before.position_basis, PositionBasis::Measured { .. })
        && let (Ok(was), Ok(is)) = (
            before.frame_in(&NodeRef::root(&stock_id), &table),
            end.frame_in(&NodeRef::root(&stock_id), &table),
        )
        && same_frame(&was, &is)
        && let Some(stock) = result.find_mut(&stock_id)
    {
        stock.position_basis = stock_before.position_basis;
    }
    notices.extend(wcs_origin_notice(fusion));
    log::debug!(
        "Fusion setup: stock min on the bed {:?}, work origin {:?}; notices {notices:?}",
        end.stock().and_then(|stock| end.bounds_in(&stock, &table)).map(|bounds| point_text(bounds.min)),
        work_origin(&end, &table).map(point_text)
    );
    // Each fixture the program placed (not the one it is seated by, nor a grounded one) says where.
    for fixture in &held {
        let placed_here = connection.is_some() && anchor.as_ref() != Some(&fixture.id);
        if let Some(member) = result.find_mut(&fixture.id) {
            member.imported = member.relation.clone().filter(|_| placed_here && !member.grounded);
        }
    }
    let used: Vec<Model> = held
        .iter()
        .filter(|fixture| !is_definition_model(&fixture.model.id) && !models.is_empty())
        .map(|fixture| fixture.model.clone())
        .collect();
    FusionPlaced { assembly: result, notices, models: used }
}

/// What to say of the WCS origin Fusion names: a stock box point that is not the program's zero.
fn wcs_origin_notice(fusion: &FusionSetupPlacement) -> Option<FusionNotice> {
    let bounds = fusion.tree.stock.as_ref()?.bounds;
    let wcs = &fusion.wcs;
    if wcs.origin_mode.as_deref() != Some("stockPoint") {
        return None;
    }
    // The program's zero in the stock's box: the WCS is along the stock's axes.
    let size =
        BoundingBox { min: [0.0; 3], max: [0, 1, 2].map(|axis| bounds.upper[axis] - bounds.lower[axis]) };
    let zero = bounds.lower.map(|value| -value + 0.0);
    let named = fusion_box_point(wcs.origin_box_point.as_deref()?, &size)?;
    (!same(named, zero))
        .then(|| FusionNotice::WcsOrigin { box_point: wcs.origin_box_point.clone().unwrap_or_default() })
}

/// The setup with its stock where its program's markers put it (`placement`): its
/// bottom-front-left corner at the offsets from its anchor where the setup has that anchor, at
/// the height its bottom rests at now; the work origin at the program's zero on it, else on its
/// top front-left corner. A setup without stock, whose anchor it has not, or on a machine no machine definition
/// has, stays as it is.
pub fn with_marked_placement(
    setup: &Assembly,
    placement: &StockPlacement,
    models: &dyn ModelSource,
) -> Assembly {
    let Some(anchor) = placement.anchor.as_ref().filter(|anchor| !anchor.id.is_empty()) else {
        return setup.clone();
    };
    let Some(kit) = definition_of_assembly(setup, models) else { return setup.clone() };
    let anchor_point = kit.table_point(&anchor.id);
    let Some(held) = setup.stock_occurrence() else { return setup.clone() };
    let id = held.id.clone();
    let before = resolve(setup, models);
    if before.point(&anchor_point).is_err() {
        return setup.clone();
    }
    // Its bottom's height: where it rests now.
    let Ok(min) =
        before.stock().and_then(|stock| before.bounds_in(&stock, &kit.table())).map(|bounds| bounds.min)
    else {
        return setup.clone();
    };
    let Some(size) = held_size(setup, models) else { return setup.clone() };
    let mut next = setup.clone();
    if let Some(stock) = next.find_mut(&id) {
        stock.relation = Some(Relation::Joint {
            to: anchor_point,
            origin: OwnRef::new(Default::default(), MIN_CORNER),
            offset: Frame3::at([round_nm(anchor.offset[0]), round_nm(anchor.offset[1]), round_nm(min[2])]),
        });
        stock.position_basis = PositionBasis::Estimated;
    }
    if let Some(wcs) = setup.wcs.as_ref().and_then(|wcs| next.find_mut(wcs)) {
        let [x, y, z] = placement.work_origin.unwrap_or([0.0, 0.0, size[2]]);
        wcs.relation = Some(Relation::Joint {
            to: GeometryRef::new(&NodeRef::root(&id), MIN_CORNER),
            origin: OwnRef::default(),
            offset: Frame3::at([x, y, z].map(round_nm)),
        });
    }
    next
}

/// How its program's markers (`marked`) set `setup` up again, against the setup as it is (`models`
/// those its fixtures are found among by name: the project's and the library's): a setup whose
/// stock came from the program (`Setup::stock_from_program`) takes the program's stock (a model of
/// the project's, `Stock::model`), its place and work origin (`with_marked_placement`); with the program's
/// Fusion setup (`MarkedStock::fusion`), what Fusion owns is set up as it says instead
/// (`with_fusion_program`): the stock's box and place, the program's fixtures (grounded ones stay),
/// the work origin and the part, where the setup places one. None where the markers leave the
/// setup as it is: a setup without stock, or with stock of its own whose program has no Fusion
/// setup.
pub fn marked_setup(plate: &Setup, marked: &MarkedStock, models: &[Model]) -> Option<ProgramAssembly> {
    if plate.stock().is_none() || (!plate.stock_from_program && marked.fusion.is_none()) {
        return None;
    }
    let stock = marked.stock.model();
    let with_stock_model: Vec<Model> = models.iter().cloned().chain([stock.clone()]).collect();
    let models = with_stock_model.as_slice();
    let source = AssemblyModels(models);
    // The program's stock, where the setup's is.
    let resized = with_stock(&plate.assembly, Some(&stock), &source);
    let (setup, notices, added) = match &marked.fusion {
        None => (with_marked_placement(&resized, &marked.placement, &source), Vec::new(), Vec::new()),
        Some(fusion) => {
            let part = plate.assembly.part_occurrence().and_then(|member| match &member.model {
                OccurrenceSource::Model { id } => Some(id.clone()),
                _ => None,
            });
            let placed = with_fusion_program(&resized, marked, fusion, models, part.as_deref());
            (placed.assembly, placed.notices, placed.models)
        }
    };
    Some(ProgramAssembly {
        assembly: setup,
        models: added.into_iter().chain([stock]).collect(),
        notices: notices.iter().map(FusionNotice::message).collect(),
    })
}
