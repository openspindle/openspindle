//! One model on its own, in its own frame (model-tab-plan.md, "One model view, two modes"): what
//! it draws and what each of the models it is made of draws, and for the model selected (the one
//! whose node, Origin or point is selected) a triad at its frame and a point mark at each of its
//! named points (no names), over a grid at Z 0 of its frame. Memoised per layer, as the
//! workspace's scene is.

use std::sync::Arc;

use glam::Mat4;
use openspindle_mesh::MeshData;
use openspindle_ports::composition::{Node, NodePath};
use openspindle_ports::{BoundingBox, Finish, Frame3, ModelRef, Visibility};
use openspindle_scene::{Grid, Mark, PickId, Scene, Segment, Solid};

use super::base::triad;
use super::convert::{Normalised, aabb, arc_id, frame_matrix, point};
use super::coordinate::point_mark;
use super::layout::{BED_MARGIN, grid_around};
use super::solids::{own_colours, scene_finish};
use super::{memoised, visibility};

/// What of a model's tree is picked or selected: the Origin of a model, a model, one of the
/// named points a model holds (its index in `Node::points`), a face or an edge of the exact
/// geometry its mesh draws (as its triangles and lines name them), or a vertex, by an edge that
/// ends at it and which end (0 its line's first point, 1 its last); the model by its place in
/// `nodes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelPick {
    Origin(usize),
    Model(usize),
    Point(usize, usize),
    Face(usize, u32),
    Edge(usize, u32),
    Vertex(usize, u32, u32),
}

impl ModelPick {
    /// Its pick id in the model's scene: a model's Origin has the even ids and its solids the odd
    /// ones; None for a point, whose dot is a mark (marks are not picked), and a face, an edge or
    /// a vertex, which are picked as their model's solid.
    pub fn id(self) -> Option<PickId> {
        match self {
            Self::Origin(index) => Some(PickId(2 * index as u64)),
            Self::Model(index) => Some(PickId(2 * index as u64 + 1)),
            Self::Point(..) | Self::Face(..) | Self::Edge(..) | Self::Vertex(..) => None,
        }
    }
}

/// A model of a model's tree: its place among them, its path, its node, and where its frame is
/// in the root's (every joint at 0).
pub struct ModelNode<'a> {
    pub index: usize,
    pub path: NodePath,
    pub node: &'a Node,
    pub frame: Mat4,
}

/// The models of the tree of `root`, the root first, each before the models it is made of.
pub fn nodes(root: &Node) -> Vec<ModelNode<'_>> {
    fn walk<'a>(node: &'a Node, path: NodePath, frame: Mat4, nodes: &mut Vec<ModelNode<'a>>) {
        nodes.push(ModelNode { index: nodes.len(), path: path.clone(), node, frame });
        for child in &node.children {
            walk(child, path.child(&child.id), frame * frame_matrix(&child.transform), nodes);
        }
    }
    let mut nodes = Vec::new();
    walk(root, NodePath::root(), Mat4::IDENTITY, &mut nodes);
    nodes
}

/// What `node` draws, as the ports name it; None for nothing.
fn drawn(node: &Node) -> Option<ModelRef> {
    node.mesh.as_ref().map(|mesh| mesh.source.clone())
}

/// `node`'s box in its own frame: its mesh's; empty where it draws nothing.
pub fn node_bounds(node: &Node) -> BoundingBox {
    node.mesh.as_ref().map_or_else(BoundingBox::default, |mesh| {
        BoundingBox::new(mesh.bounding_box.min, mesh.bounding_box.max)
    })
}

/// How a model of the tree is drawn: in its material, else where its meshes have no colours of
/// their own; and whether its meshes are drawn in their own colours (it has no material).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelFinish {
    pub finish: Finish,
    pub own_colours: bool,
}

/// What a model's scene is built from.
pub struct ModelSceneInput<'a> {
    /// The root model, in its own frame: its Origin at 0, 0, 0.
    pub node: &'a Node,
    /// How the model at a path of the tree is drawn.
    pub finish: &'a dyn Fn(&NodePath) -> ModelFinish,
    /// A model's decoded mesh, once it is ready: the app's single `Arc` for the key.
    pub mesh: &'a dyn Fn(&ModelRef) -> Option<Arc<MeshData>>,
    /// How the grid shows (the views' Visibility).
    pub grid: Visibility,
    /// What is selected: a point's mark is bordered in the selection's colour.
    pub highlight: Option<ModelPick>,
}

/// A layer and what it was made from.
type Held<K, T> = Option<(K, Arc<Vec<T>>)>;

/// What the marks are made from: the model's revision and what is selected.
type HighlightKey = (u64, Option<ModelPick>);

/// The model of the tree `pick` concerns (its place in `nodes`).
fn focus(pick: Option<ModelPick>) -> Option<usize> {
    match pick? {
        ModelPick::Model(index)
        | ModelPick::Origin(index)
        | ModelPick::Point(index, _)
        | ModelPick::Face(index, _)
        | ModelPick::Edge(index, _)
        | ModelPick::Vertex(index, ..) => Some(index),
    }
}

/// The last model's scene, each layer with what it was made from.
#[derive(Default)]
pub struct ModelSceneMemo {
    /// The model the layers were made from, and how often it changed.
    node: Option<Node>,
    revision: u64,
    /// Each solid's mesh identity in build order (0 for none).
    meshes: Vec<usize>,
    grid: Option<((usize, Visibility), Arc<Grid>)>,
    solids: Held<SolidsKey, Solid>,
    overlays: Held<HighlightKey, Segment>,
    marks: Held<HighlightKey, Mark>,
    scene: Option<Arc<Scene>>,
}

impl std::fmt::Debug for ModelSceneMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelSceneMemo").field("revision", &self.revision).finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq)]
struct SolidsKey {
    revision: u64,
    finishes: Vec<ModelFinish>,
    meshes: Vec<usize>,
}

/// The scene of `input`'s model. Each layer whose inputs are unchanged is the same `Arc` as last
/// time, and so is the scene when every layer is.
pub fn model_scene(input: &ModelSceneInput<'_>, memo: &mut ModelSceneMemo) -> Arc<Scene> {
    let node = input.node;
    if memo.node.as_ref() != Some(node) {
        memo.node = Some(node.clone());
        memo.revision += 1;
    }
    let revision = memo.revision;
    memo.meshes.clear();
    for drawn in nodes(node).iter().filter_map(|held| drawn(held.node)) {
        memo.meshes.push((input.mesh)(&drawn).as_ref().map_or(0, arc_id));
    }

    let meshes = &memo.meshes;
    let finishes: Vec<ModelFinish> = nodes(node).iter().map(|held| (input.finish)(&held.path)).collect();
    let solids = memoised(
        &mut memo.solids,
        |k| k.revision == revision && k.finishes == finishes && k.meshes == *meshes,
        || SolidsKey { revision, finishes: finishes.clone(), meshes: meshes.clone() },
        || solids(input, &finishes),
    );
    // The grid under every part, else under its box and Origin.
    let grid_key = (arc_id(&solids), input.grid);
    let grid = memoised(
        &mut memo.grid,
        |k| *k == grid_key,
        || grid_key,
        || grid_around(&solids, glam::Vec2::ZERO, input.grid).unwrap_or_else(|| grid_of(node, input.grid)),
    );
    // A face, an edge or a vertex selected is stroked by the view's selection, over the scene.
    let key = (revision, input.highlight);
    let overlays =
        memoised(&mut memo.overlays, |k| *k == key, || key, || triads(node, focus(input.highlight)));
    let marks = memoised(&mut memo.marks, |k| *k == key, || key, || marks(input));

    if let Some(scene) = &memo.scene
        && Arc::ptr_eq(&scene.grid, &grid)
        && Arc::ptr_eq(&scene.solids, &solids)
        && Arc::ptr_eq(&scene.overlays, &overlays)
        && Arc::ptr_eq(&scene.marks, &marks)
    {
        return Arc::clone(scene);
    }
    // The layers a model has none of stay the same `Arc`s.
    let rest = memo.scene.as_deref().cloned().unwrap_or_default();
    let scene = Arc::new(Scene { grid, solids, overlays, marks, ..rest });
    memo.scene = Some(Arc::clone(&scene));
    scene
}

/// A solid for each model the tree draws, in its finish (`finishes`, as `nodes` orders them): a
/// box as its box in its model's frame, a mesh where its model's frame puts it, its box there
/// until it is read (as the outline places a fixture's).
fn solids(input: &ModelSceneInput<'_>, finishes: &[ModelFinish]) -> Vec<Solid> {
    nodes(input.node)
        .into_iter()
        .filter_map(|ModelNode { index, node, frame, .. }| {
            let mesh = node.mesh.as_ref()?;
            let model = mesh.source.clone();
            let looks = finishes.get(index)?;
            let bounds = aabb(&node_bounds(node).normalised());
            let (placement, fallback) = match model {
                ModelRef::Box { .. } => (frame, bounds),
                _ => {
                    let mesh_frame = frame_matrix(&mesh.frame);
                    (frame * mesh_frame, bounds.transformed(&mesh_frame.inverse()))
                }
            };
            Some(Solid {
                fallback,
                mesh: (input.mesh)(&model),
                placement,
                finish: scene_finish(&looks.finish, 1.0),
                edges: true,
                own_colours: looks.own_colours && own_colours(&model),
                pick: ModelPick::Model(index).id(),
                pick_through: false,
            })
        })
        .collect()
}

/// A triad at the Origin of the model `focus` (its place in `nodes`).
fn triads(root: &Node, focus: Option<usize>) -> Vec<Segment> {
    let mut lines = Vec::new();
    for ModelNode { index, frame, .. } in nodes(root).into_iter().filter(|node| Some(node.index) == focus) {
        triad(&placement_of(&frame), ModelPick::Origin(index).id(), &mut lines);
    }
    lines
}

/// The frame a matrix puts a model in.
pub(crate) fn placement_of(frame: &Mat4) -> Frame3 {
    let vector = |column: glam::Vec4| [column.x, column.y, column.z].map(f64::from);
    Frame3 {
        origin: vector(frame.w_axis),
        x: vector(frame.x_axis),
        y: vector(frame.y_axis),
        z: vector(frame.z_axis),
    }
}

/// A point mark at each named point of the model selected, in its frame, the selected one
/// bordered in the selection's colour.
fn marks(input: &ModelSceneInput<'_>) -> Vec<Mark> {
    let highlight = input.highlight;
    let mut marks = Vec::new();
    let focus = focus(highlight);
    for ModelNode { index, node, frame, .. } in
        nodes(input.node).into_iter().filter(|node| Some(node.index) == focus)
    {
        for (at, item) in node.points.iter().enumerate() {
            let selected = highlight == Some(ModelPick::Point(index, at));
            let [x, y, z] = item.position;
            marks.push(point_mark(frame.transform_point3(point(x, y, z)), selected));
        }
    }
    marks
}

/// The grid of a model that draws nothing: at Z 0 of its frame, under its box and its Origin with
/// the viewer's margin, its axes through the Origin.
fn grid_of(node: &Node, shown: Visibility) -> Grid {
    let bounds = node_bounds(node).normalised();
    let area = BoundingBox::new(
        [bounds.min[0].min(0.0) - BED_MARGIN, bounds.min[1].min(0.0) - BED_MARGIN, 0.0],
        [bounds.max[0].max(0.0) + BED_MARGIN, bounds.max[1].max(0.0) + BED_MARGIN, bounds.max[2].max(0.0)],
    );
    Grid {
        area: aabb(&area),
        origin: glam::Vec2::ZERO,
        shown: shown != Visibility::Hide,
        opacity: visibility::strength(shown),
    }
}
