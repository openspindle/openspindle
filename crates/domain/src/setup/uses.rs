//! Edits of a setup's occurrences (composition audit §4 P3a): add an occurrence of a model where a relation puts
//! it, mount it elsewhere, set where its joints are and its parts' poses, its flags (grounded, suppressed,
//! may be cut), or remove it. The same for any occurrence of any model: an edit is refused
//! with a reason when it leaves the setup with something it cannot place that it could before.
//!
//! A setup takes an edit on its assembly (`with_use_edit`); a move of an occurrence moves its relation
//! (`moved`).

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use super::composition::AssemblyModels;
use super::setup::Setup;
use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::catalog::{NO_DEFINITION, definition_of_assembly};
use crate::models::composition::{
    Assembly, JointState, Model, ModelSource, NodeId, NodePath, Occurrence, OccurrenceSource, PositionBasis,
    Problem, Relation, resolve,
};
use crate::models::library::is_definition_model;
use crate::primitives::{Point3, schema_issue};

/// What edits an occurrence's flags: each one given set, the others left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OccurrenceFlags {
    /// Grounded: edits and imports leave its relation alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grounded: Option<bool>,
    /// Suppressed: left out of what the setup draws and collides with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<bool>,
    /// The tool may cut it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machinable: Option<bool>,
}

/// An edit of a setup's occurrences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OccurrenceEdit {
    /// An occurrence added where its relation puts it.
    Add {
        #[serde(rename = "occurrence")]
        member: Box<Occurrence>,
    },
    /// An occurrence placed by another relation.
    Mount {
        id: NodeId,
        relation: Relation,
    },
    /// Where an occurrence has a jointed node of its model; at 0 for none.
    Joint {
        id: NodeId,
        node: NodePath,
        state: Option<JointState>,
    },
    /// Where an occurrence has a node of its model in its parent; where the model has it for none.
    Pose {
        id: NodeId,
        node: NodePath,
        pose: Option<Frame3>,
    },
    Flags {
        id: NodeId,
        flags: OccurrenceFlags,
    },
    /// How sure the setup is of where an occurrence is: confirmed or measured on the machine (`Measured`),
    /// or only as good as how it was put there.
    Certainty {
        id: NodeId,
        certainty: PositionBasis,
    },
    /// An occurrence moved by `delta`, mm in the table's coordinates (`moved`): its relation moved.
    Move {
        id: NodeId,
        delta: Point3,
    },
    /// An occurrence under another name.
    Rename {
        id: NodeId,
        name: String,
    },
    /// An occurrence removed; refused while another is placed on it.
    Remove {
        id: NodeId,
    },
}

/// An occurrence of `model` with the id `id` where `relation` puts it.
pub fn occurrence_of(model: &Model, id: &str, relation: Relation) -> Occurrence {
    Occurrence::new(id, &model.name, OccurrenceSource::Model { id: model.id.clone() }, Some(relation))
}

/// Whether any occurrence but `id` places by it: its relation or a joint state names it.
fn placed_on(setup: &Assembly, id: &NodeId) -> Option<String> {
    setup
        .occurrences()
        .into_iter()
        .filter(|member| member.id != *id)
        .find(|member| {
            let by_relation = member
                .relation
                .as_ref()
                .is_some_and(|relation| relation.references().iter().any(|point| point.occurrence == *id));
            let by_joint = member
                .joints
                .values()
                .any(|state| matches!(state, JointState::Contact { other, .. } if other.occurrence == *id));
            by_relation || by_joint
        })
        .map(|member| member.name.clone())
}

fn invalid(invalid: Invalid) -> String {
    invalid.0
}

/// The setup as `edit` makes it, resolved with `models`; refused where the occurrence is not there, is
/// the machine (which nothing places), is grounded against the edit, or where the setup then has
/// something it cannot place, or place within its joints' limits, that it could before.
pub fn edited(setup: &Assembly, edit: &OccurrenceEdit, models: &dyn ModelSource) -> Result<Assembly, String> {
    edited_all(setup, std::slice::from_ref(edit), models)
}

/// The setup as `edits` make it together, refused as `edited` refuses, by the first that cannot
/// be made, or where the setup has something it cannot place only when they are all made: uses
/// placed on each other move in one.
pub fn edited_all(
    setup: &Assembly,
    edits: &[OccurrenceEdit],
    models: &dyn ModelSource,
) -> Result<Assembly, String> {
    let mut next = setup.clone();
    for edit in edits {
        next = apply(&next, edit)?;
    }
    next.validate().map_err(invalid)?;
    let before = resolve(setup, models);
    let after = resolve(&next, models);
    // Mates are added one by one: a relation mounted may hold too few yet, or ones that do not
    // fit, which the setup then reports; what it names must be there.
    let mounted = edits.iter().any(|edit| matches!(edit, OccurrenceEdit::Mount { .. }));
    let taken = |problem: &Problem| {
        mounted
            && !matches!(
                problem,
                Problem::MissingModel { .. }
                    | Problem::MissingUse { .. }
                    | Problem::MissingNode { .. }
                    | Problem::MissingPoint { .. }
                    | Problem::Cycle { .. }
            )
    };
    match after.problems().iter().find(|problem| !before.problems().contains(problem) && !taken(problem)) {
        Some(problem) => Err(problem.to_string()),
        None => Ok(next),
    }
}

fn apply(setup: &Assembly, edit: &OccurrenceEdit) -> Result<Assembly, String> {
    let gone = || "It is no longer on the setup.".to_owned();
    let machine = |id: &NodeId| *id == setup.machine.id;
    let mut next = setup.clone();
    match edit {
        OccurrenceEdit::Add { member } => {
            if setup.find(&member.id).is_some() {
                return Err("The setup already has it.".to_owned());
            }
            if member.relation.is_none() {
                return Err(format!("\"{}\" is not placed.", member.name));
            }
            next.occurrences.push((**member).clone());
        }
        OccurrenceEdit::Mount { id, relation } => {
            if machine(id) {
                return Err("The machine is where everything else is placed.".to_owned());
            }
            let member = next.find_mut(id).ok_or_else(gone)?;
            if member.grounded {
                return Err(format!("{} is grounded. Unground it to move it.", member.name));
            }
            member.relation = Some(relation.clone());
        }
        OccurrenceEdit::Joint { id, node, state } => {
            let member = next.find_mut(id).ok_or_else(gone)?;
            match state {
                Some(state) => member.joints.insert(node.clone(), state.clone()),
                None => member.joints.remove(node),
            };
        }
        OccurrenceEdit::Pose { id, node, pose } => {
            if node.is_root() {
                return Err("A use is placed by its relation, not a pose.".to_owned());
            }
            let member = next.find_mut(id).ok_or_else(gone)?;
            if member.grounded {
                return Err(format!("{} is grounded. Unground it to move it.", member.name));
            }
            match pose {
                Some(pose) => member.transform_overrides.insert(node.clone(), *pose),
                None => member.transform_overrides.remove(node),
            };
        }
        OccurrenceEdit::Move { .. } => return Err("A move is made by its relation.".to_owned()),
        OccurrenceEdit::Certainty { id, certainty } => {
            if machine(id) {
                return Err("The machine is where its anchors are read.".to_owned());
            }
            next.find_mut(id).ok_or_else(gone)?.position_basis = *certainty;
        }
        OccurrenceEdit::Flags { id, flags } => {
            if machine(id) && (flags.grounded.is_some() || flags.suppressed == Some(true)) {
                return Err("The machine is always there and never moves.".to_owned());
            }
            let member = next.find_mut(id).ok_or_else(gone)?;
            member.grounded = flags.grounded.unwrap_or(member.grounded);
            member.suppressed = flags.suppressed.unwrap_or(member.suppressed);
            member.machinable = flags.machinable.unwrap_or(member.machinable);
        }
        OccurrenceEdit::Rename { id, name } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("Enter a name.".to_owned());
            }
            next.find_mut(id).ok_or_else(gone)?.name = name.to_owned();
        }
        OccurrenceEdit::Remove { id } => {
            if machine(id) {
                return Err("The setup is on its machine.".to_owned());
            }
            let held = setup.find(id).ok_or_else(gone)?;
            if held.grounded {
                return Err(format!("{} is grounded. Unground it to remove it.", held.name));
            }
            if let Some(other) = placed_on(setup, id) {
                return Err(format!("{other} is placed on {}.", held.name));
            }
            next.remove(id).ok_or_else(gone)?;
            if next.wcs.as_ref() == Some(id) {
                next.wcs = None;
            }
        }
    }
    Ok(next)
}

impl OccurrenceEdit {
    /// The occurrence it edits.
    fn target(&self) -> &NodeId {
        match self {
            OccurrenceEdit::Add { member } => &member.id,
            OccurrenceEdit::Mount { id, .. }
            | OccurrenceEdit::Joint { id, .. }
            | OccurrenceEdit::Pose { id, .. }
            | OccurrenceEdit::Flags { id, .. }
            | OccurrenceEdit::Move { id, .. }
            | OccurrenceEdit::Certainty { id, .. }
            | OccurrenceEdit::Rename { id, .. }
            | OccurrenceEdit::Remove { id } => id,
        }
    }
}

/// An occurrence's relation moved by `delta` in the table's coordinates: an occurrence placed on a point by its
/// offset, along the point's axes; a mated one along what its mates leave free (along a face, along
/// an edge), as far as it can go `delta`'s way there. Refused where nothing of it can move so.
pub fn moved(
    setup: &Assembly,
    id: &NodeId,
    delta: Point3,
    models: &dyn ModelSource,
) -> Result<Relation, String> {
    let member = setup.find(id).ok_or("It is no longer on the setup.")?;
    if member.grounded {
        return Err(format!("{} is grounded. Unground it to move it.", member.name));
    }
    let relation = member.relation.as_ref().ok_or("The machine is where everything else is placed.")?;
    let resolved = resolve(setup, models);
    let kit = definition_of_assembly(setup, models).ok_or(NO_DEFINITION)?;
    let table = resolved.frame(&kit.table()).map_err(|problem| problem.to_string())?;
    let along = table.turn(delta);
    match relation {
        Relation::Joint { to: on, origin: by, offset } => {
            let axes = resolved.frame(&on.node_ref()).map_err(|problem| problem.to_string())?;
            let step = axes.unturn(along);
            let origin = [0, 1, 2].map(|axis| round_nm(offset.origin[axis] + step[axis]));
            Ok(Relation::Joint { to: on.clone(), origin: by.clone(), offset: offset.with_origin(origin) })
        }
        Relation::Constrained { constraints: mates, dof_offset: free } => {
            // Along what the mates leave free, in the frame `dof_offset` is applied in.
            let freedom = resolved.freedom(id).ok_or("It is not placed where it can be moved.")?;
            if !freedom.moves.contains(&true) {
                return Err(format!("{} is held where it is by its mates.", member.name));
            }
            let step = freedom.frame.unturn(along);
            let origin = [0, 1, 2].map(|axis| match freedom.moves[axis] {
                true => round_nm(free.origin[axis] + step[axis]),
                false => free.origin[axis],
            });
            Ok(Relation::Constrained { constraints: mates.clone(), dof_offset: free.with_origin(origin) })
        }
    }
}

/// The setup with `edit` made of its assembly (`edited`), `model` (the Models library's, for an occurrence
/// added of it) found besides its own; and that model where the setup now uses it, for the project
/// to keep. An occurrence a role of the setup names (`Setup::has_role`) is not removed here, and the part
/// is placed by its program, or by hand.
pub fn with_use_edit(
    plate: &Setup,
    edit: &OccurrenceEdit,
    model: Option<&Model>,
) -> Result<(Setup, Option<Model>), String> {
    let roles = &plate.assembly;
    if roles.part.as_ref() == Some(edit.target())
        && !matches!(edit, OccurrenceEdit::Flags { .. } | OccurrenceEdit::Mount { .. })
    {
        return Err("The part is placed by its program, or by hand.".to_owned());
    }
    if let OccurrenceEdit::Remove { id } = edit
        && roles.has_role(id)
    {
        return Err("The setup's machine, work origin, stock and part stay on it.".to_owned());
    }
    let mut models = plate.models.0.as_ref().clone();
    let added = match (edit, model) {
        (OccurrenceEdit::Add { member }, Some(model))
            if matches!(&member.model, OccurrenceSource::Model { id } if *id == model.id)
                && !is_definition_model(&model.id)
                && !models.iter().any(|held| held.id == model.id) =>
        {
            models.push(model.clone());
            Some(model.clone())
        }
        _ => None,
    };
    let source = AssemblyModels(&models);
    let edit = match edit {
        OccurrenceEdit::Move { id, delta } => {
            OccurrenceEdit::Mount { id: id.clone(), relation: moved(&plate.assembly, id, *delta, &source)? }
        }
        edit => edit.clone(),
    };
    let setup = edited(&plate.assembly, &edit, &source)?;
    if let Some(issue) = schema_issue(setup.validate()) {
        return Err(issue);
    }
    Ok((Setup { assembly: setup, ..plate.clone() }, added))
}
