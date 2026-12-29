//! A setup's assembly as the outline's tree of nodes (`NodeOutline`): the machine's node, the
//! nodes of its model, then each occurrence grouped under it with its own, every frame in bed
//! coordinates (the table's, `Resolved::frame_in`).

use std::collections::BTreeMap;

use openspindle_domain::geometry::rotation::{Frame3, round_nm};
use openspindle_domain::machines::catalog::definition_of_assembly;
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_domain::materials::material::MaterialRef;
use openspindle_domain::models::composition::{
    Assembly, Model, ModelSource, Node, NodePath, NodeRef, Occurrence, OccurrenceSource, Problem, Resolved,
    ResolvedNode,
};
use openspindle_domain::models::naming::model_key;
use openspindle_domain::setup::item_edges::{ItemEdge, item_edges};
use openspindle_domain::setup::setup_items::AssemblySubject;
use openspindle_ports::Finish;
use openspindle_ports::composition::{EdgeOutline, JointOutline, MeshOutline, NodeOutline, NodePoint};

use crate::outline::{block_faces, is_pcb};

/// The node a problem is about; None for one that names no single node.
fn owner(problem: &Problem) -> Option<NodeRef> {
    match problem {
        Problem::MissingModel { use_id, .. }
        | Problem::MissingUse { use_id, .. }
        | Problem::NoRelation { use_id }
        | Problem::Needs { use_id, .. }
        | Problem::NoAxis { use_id, .. }
        | Problem::Unsupported { use_id, .. }
        | Problem::Free { use_id }
        | Problem::Apart { use_id, .. }
        | Problem::Askew { use_id, .. }
        | Problem::Parallel { use_id, .. }
        | Problem::Seat { use_id, .. } => Some(NodeRef::root(use_id)),
        Problem::NotAJoint { node }
        | Problem::TouchTurns { node }
        | Problem::TouchUnmoved { node }
        | Problem::TouchParallel { node }
        | Problem::JointLimit { node, .. }
        | Problem::Unresolved { node } => Some(node.clone()),
        Problem::MissingNode { .. }
        | Problem::MissingPoint { .. }
        | Problem::NoBox { .. }
        | Problem::Cycle { .. }
        | Problem::NoWorkOrigin
        | Problem::NoStock => None,
    }
}

struct Tree<'a> {
    setup: &'a Assembly,
    models: &'a dyn ModelSource,
    resolved: &'a Resolved,
    /// The table, and its frame in the machine's coordinates: table coordinates are the table's.
    table: Option<(NodeRef, Frame3)>,
    problems: BTreeMap<NodeRef, Vec<String>>,
    /// The edges of the occurrences' tops (`item_edges`), which their nodes carry.
    edges: Vec<ItemEdge>,
}

/// The tree of a setup's nodes, its occurrences of `models`, as `resolved` places them.
pub(crate) fn tree(setup: &Assembly, models: &dyn ModelSource, resolved: &Resolved) -> NodeOutline {
    let mut problems: BTreeMap<NodeRef, Vec<String>> = BTreeMap::new();
    let machine = NodeRef::root(&setup.machine.id);
    for problem in resolved.problems() {
        problems
            .entry(owner(problem).unwrap_or_else(|| machine.clone()))
            .or_default()
            .push(problem.to_string());
    }
    let kit = definition_of_assembly(setup, models);
    let table = kit
        .map(MachineDefinition::table)
        .and_then(|table| Some((table.clone(), resolved.frame(&table).ok()?)));
    let edges = item_edges(AssemblySubject { assembly: setup, resolved: resolved.clone(), definition: kit });
    let tree = Tree { setup, models, resolved, table, problems, edges };
    tree.member(&setup.machine)
}

impl Tree<'_> {
    /// An occurrence: its root node, the nodes of its model below it, then the occurrences it is the parent of
    /// (`Setup::parent`).
    fn member(&self, member: &Occurrence) -> NodeOutline {
        let model = match &member.model {
            OccurrenceSource::Model { id } => self.models.model(id),
            OccurrenceSource::FixedBox { .. }
            | OccurrenceSource::RelativeBox { .. }
            | OccurrenceSource::CoordinateSystem => None,
        };
        let root = model.map(|model| &model.root);
        let mut outline = self.node(member, model, root, NodePath::root());
        let under = self.setup.occurrences.iter().filter(|other| *self.setup.parent(other) == member.id);
        outline.children.extend(under.map(|child| self.member(child)));
        outline
    }

    /// The node of `member`'s model at `path` (`node`, where it has a model), and the nodes below
    /// it. A node the setup cannot place has no frame, mesh or points.
    fn node(
        &self,
        member: &Occurrence,
        model: Option<&Model>,
        node: Option<&Node>,
        path: NodePath,
    ) -> NodeOutline {
        let at = NodeRef::new(&member.id, path.clone());
        let root = path.is_root();
        let children = node
            .into_iter()
            .flat_map(|node| &node.children)
            .map(|child| self.node(member, model, Some(child), path.child(&child.id)))
            .collect();
        let outline = NodeOutline {
            node: at.clone(),
            // An occurrence's root is named as the occurrence is.
            name: match (root, node) {
                (false, Some(node)) => node.name.clone(),
                _ => member.name.clone(),
            },
            categories: model.map(|model| model.categories.iter().copied().collect()).unwrap_or_default(),
            model: model.filter(|_| root).map(|model| model.id.clone()),
            key: model.filter(|_| root).map(|model| model_key(&model.name)),
            relation: member.relation.clone().filter(|_| root),
            world: None,
            position_basis: member.position_basis,
            mesh: None,
            finish: None,
            appearance: None,
            top: None,
            bounding_box: None,
            body: None,
            origin: None,
            points: Vec::new(),
            edges: self
                .edges
                .iter()
                .filter(|edge| edge.r#ref.occurrence == at.occurrence && edge.r#ref.node == at.node)
                .map(|edge| EdgeOutline {
                    edge: edge.r#ref.clone(),
                    label: edge.label.clone(),
                    start: edge.start,
                    end: edge.end,
                })
                .collect(),
            joint: None,
            suppressed: member.suppressed,
            grounded: member.grounded,
            machinable: member.machinable,
            problems: self.problems.get(&at).cloned().unwrap_or_default(),
            children,
        };
        let (Ok(resolved), Some((on, table))) = (self.resolved.node(&at), &self.table) else {
            return outline;
        };
        let Ok(world) = self.resolved.frame_in(&at, on) else { return outline };
        let bed = |point: [f64; 3]| table.local(point).map(round_nm);
        let Faces { finish, top, material } = faces(model, resolved);
        NodeOutline {
            name: resolved.name.clone(),
            world: Some(world),
            position_basis: resolved.position_basis,
            mesh: resolved.mesh.as_ref().map(|mesh| MeshOutline {
                source: mesh.source.clone(),
                frame: mesh.frame,
                bounding_box: mesh.bounding_box,
                collision_boxes: mesh.collision_boxes.clone(),
            }),
            finish,
            appearance: material,
            top,
            bounding_box: resolved.bounding_box,
            body: resolved.body.clone(),
            origin: Some(bed(resolved.world.origin)),
            points: resolved
                .points
                .iter()
                .map(|held| {
                    let mut point = held.point.clone();
                    point.position = bed(point.position);
                    point.direction = point.direction.map(|axis| table.unturn(axis));
                    NodePoint { point, position_basis: held.position_basis }
                })
                .collect(),
            joint: node.filter(|node| !node.joint.is_rigid()).map(|node| JointOutline {
                motion: node.joint,
                value: resolved.joint.unwrap_or(0.0),
                state: member.joints.get(&path).cloned(),
            }),
            suppressed: resolved.suppressed,
            machinable: resolved.machinable,
            ..outline
        }
    }
}

/// How a node is drawn: its finish, its box's top where that differs, or the library material it
/// is drawn in.
struct Faces {
    finish: Option<Finish>,
    top: Option<Finish>,
    material: Option<String>,
}

/// How a node is drawn: in its node's material, else its model's: one of the model's own as its
/// finish, the library's by id; a node of no material in its mesh's own colours (no finish). A
/// model whose physical material is a PCB blank's (the stock) has its box's top drawn as its
/// copper, in its colour, over the laminate (`block_faces`).
fn faces(model: Option<&Model>, resolved: &ResolvedNode) -> Faces {
    let chosen = resolved.appearance.as_ref().or(model.and_then(|model| model.appearance.as_ref()));
    let faces = match chosen {
        Some(MaterialRef::Model(id)) => {
            let own = model.and_then(|model| model.own_material(id)).map(Finish::material);
            Faces { finish: own, top: None, material: None }
        }
        Some(MaterialRef::Library(id)) => Faces { finish: None, top: None, material: Some(id.clone()) },
        None => Faces { finish: None, top: None, material: None },
    };
    let physical = model.and_then(|model| model.physical_material.as_deref());
    match (physical, faces.finish) {
        (Some(physical), Some(finish)) if is_pcb(physical) => {
            let (top, body) = block_faces(finish.color, physical);
            Faces { finish: Some(body), top: (top != body).then_some(top), material: None }
        }
        _ => faces,
    }
}
