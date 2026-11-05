//! A design sent from Autodesk Fusion as a tree (Send fixture, `POST /v2/sends/<id>/tree`): its
//! occurrences as nodes, Fusion's slides and turns as their joints, each node mounted in its
//! parent at its joint's 0.

use std::collections::BTreeSet;

use openspindle_domain::geometry::rotation::round_nm;
use openspindle_domain::models::composition::{JointMotion, Node, NodeId, NodePath};
use openspindle_domain::primitives::{COORDINATE_LIMIT, Point3};

use crate::platform::fusion::{FusionJoint, FusionJointKind};

/// How far a joint Fusion leaves unlimited at an end goes: anywhere on the setup along a slide,
/// a whole turn about a turn.
const OPEN_SLIDE: f64 = COORDINATE_LIMIT;
const OPEN_TURN: f64 = 360.0;

/// A joint as the node it moves has it: the node, its joint, how far it is moved now, and the
/// node beside it that it moves against (None: its parent).
struct Moved {
    path: NodePath,
    joint: JointMotion,
    value: f64,
    against: Option<NodePath>,
}

/// A path the add-in sends: the ids of the nodes from the root down; none for the root.
fn path(ids: &[String]) -> NodePath {
    NodePath(ids.iter().map(|id| NodeId::new(id)).collect())
}

/// A direction the add-in sent (of length 1 to its rounding), made a unit vector.
fn unit(axis: Point3) -> Point3 {
    let length = axis.iter().map(|value| value * value).sum::<f64>().sqrt();
    axis.map(|value| value / length + 0.0)
}

/// The node a slide or a turn moves in its parent: `one` where `two` is its parent or beside it
/// (Fusion moves a joint's first occurrence relative to its second), `two`, along the axis the
/// other way, where `one` is its parent. None for any other pair, a joint without an axis or a
/// value, and a rigid or unsupported one.
fn moved(joint: &FusionJoint) -> Option<Moved> {
    let open = match joint.kind {
        FusionJointKind::Prismatic => OPEN_SLIDE,
        FusionJointKind::Revolute => OPEN_TURN,
        FusionJointKind::Rigid | FusionJointKind::Unsupported => return None,
    };
    let value = joint.value?;
    let (one, two) = (path(&joint.one), path(&joint.two));
    let (one_parent, two_parent) = (one.parent(), two.parent());
    let (path, axis, against) = if one_parent.as_ref() == Some(&two) {
        (one.clone(), unit(joint.axis_one?), None)
    } else if one_parent.is_some() && one_parent == two_parent {
        (one.clone(), unit(joint.axis_one?), Some(two.clone()))
    } else if two_parent.as_ref() == Some(&one) {
        (two.clone(), unit(joint.axis_two?).map(|component| -component + 0.0), None)
    } else {
        return None;
    };
    let (min, max) = (joint.min.unwrap_or(-open), joint.max.unwrap_or(open));
    let joint = match joint.kind {
        FusionJointKind::Prismatic => JointMotion::Slider { axis, min, max },
        _ => JointMotion::Revolute { axis, min, max },
    };
    Some(Moved { path, joint, value, against })
}

/// `root`, the sent design `name`'s nodes, with Fusion's slides and turns (`joints`) as their
/// joints, each node mounted at its joint's 0 (`mount ∘ joint(−value)`, to the nm). A joint moves
/// one node, against its parent or a node beside it that does not move itself; any other joint
/// is left out, and the log says so.
pub fn with_joints(mut root: Node, joints: &[FusionJoint], name: &str) -> Node {
    let mut found: Vec<Moved> = Vec::new();
    for joint in joints {
        match moved(joint) {
            Some(moved) if found.iter().all(|held| held.path != moved.path) => found.push(moved),
            Some(_) => {
                log::info!("Fusion design {name}: the joint {} moves a part another joint moves", joint.name)
            }
            None if joint.kind == FusionJointKind::Rigid => {}
            None => {
                log::info!("Fusion design {name}: the joint {} is not one of its parts' joints", joint.name)
            }
        }
    }
    let moving: BTreeSet<NodePath> = found.iter().map(|moved| moved.path.clone()).collect();
    for moved in found {
        if moved.against.as_ref().is_some_and(|against| moving.contains(against)) {
            log::info!("Fusion design {name}: {} moves against a part that moves itself", moved.path);
            continue;
        }
        let Some(node) = root.at_mut(&moved.path) else { continue };
        let mount = node.transform.compose(&moved.joint.frame(-moved.value)).snapped();
        node.transform = mount.with_origin(mount.origin.map(round_nm));
        node.joint = moved.joint;
    }
    root
}
