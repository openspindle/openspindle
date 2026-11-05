//! A document in Design mode (model-tab-plan.md, "One model view, two modes"): a model of the
//! Models library (a machine, a fixture, any model). Its tree and the 3D view select the same
//! nodes of it; the panel of the node selected edits it (`design_inspector`).

use std::sync::Arc;

use openspindle_app::{
    AppState, Command, DesignCmd, DesignItem, Dialog, Document, SelectionFilter, ShellCmd, ViewportId,
};
use openspindle_ports::composition::{Entity, MaterialRef, Node, NodePath};
use openspindle_ports::host::ModelInfo;
use openspindle_ports::{BoundingBox, Finish, Rgb};

use super::model_tree::{self, TreeInput};
use super::{action, design_inspector};
use crate::icon::IconId;
use crate::scene_build::{
    ModelFinish, ModelPick, ModelSceneInput, ModelSceneMemo, Visibilities, model_scene, node_bounds, nodes,
    placement_of,
};
use crate::vm::{
    ActionVm, BodyOwner, BodyVm, DesignMoveTarget, DesignMoveVm, DesignVm, MenuEntryVm, PickEntryVm,
    PickTable, SelectVm, TextFieldVm, TextTarget, TreeActionVm, TreeNodeVm, TreeVm,
};

/// What a Design document's page keeps between frames: its model's scene.
#[derive(Default)]
pub(super) struct DesignMemo {
    scene: ModelSceneMemo,
}

/// What selecting `item` (None for nothing) in `document` emits.
pub(super) fn select(document: &Document, item: Option<DesignItem>) -> Command {
    Command::Shell(ShellCmd::Design { document: document.id, cmd: DesignCmd::Select(item) })
}

/// What of the model's scene `item` is.
fn model_pick(root: &Node, item: &DesignItem) -> Option<ModelPick> {
    let all = nodes(root);
    let index = |path: &NodePath| all.iter().position(|node| node.path == *path);
    match item {
        DesignItem::Model(path) => index(path).map(ModelPick::Model),
        DesignItem::Origin(path) => index(path).map(ModelPick::Origin),
        DesignItem::Point { holder, id } => {
            let at = index(holder)?;
            let point = all[at].node.points.iter().position(|point| point.id == *id)?;
            Some(ModelPick::Point(at, point))
        }
        DesignItem::Face { node, face } => index(node).map(|at| ModelPick::Face(at, *face)),
        DesignItem::Edge { node, edge } => index(node).map(|at| ModelPick::Edge(at, *edge)),
        // A vertex is drawn where an edge's line ends at it.
        DesignItem::Vertex { node, vertex } => {
            let at = index(node)?;
            let geometry = all[at].node.mesh.as_ref()?.geometry.as_ref()?;
            let (edge, end) = geometry.edges.iter().enumerate().find_map(|(index, edge)| {
                edge.vertices.iter().position(|of| of == vertex).map(|end| (index as u32, end as u32))
            })?;
            Some(ModelPick::Vertex(at, edge, end))
        }
    }
}

/// The face, edge or vertex `item` is, with the pick id of the model it is of.
fn selected_entity(root: &Node, item: &DesignItem) -> Option<(openspindle_scene::PickId, Entity)> {
    let (path, entity) = match item {
        DesignItem::Face { node, face } => (node, Entity::Face(*face)),
        DesignItem::Edge { node, edge } => (node, Entity::Edge(*edge)),
        DesignItem::Vertex { node, vertex } => (node, Entity::Vertex(*vertex)),
        DesignItem::Model(_) | DesignItem::Origin(_) | DesignItem::Point { .. } => return None,
    };
    let all = nodes(root);
    let held = all.iter().find(|node| node.path == *path)?;
    Some((ModelPick::Model(held.index).id()?, entity))
}

/// What the view frames: the model's box, and its Origin.
fn fitted(node: &Node) -> BoundingBox {
    let bounds = node_bounds(node);
    let min = [0, 1, 2].map(|axis| bounds.min[axis].min(bounds.max[axis]).min(0.0));
    let max = [0, 1, 2].map(|axis| bounds.min[axis].max(bounds.max[axis]).max(0.0));
    BoundingBox::new(min, max)
}

/// What the scene's picks point at: each model's solids, a click selecting the vertex, the edge or
/// the face under it where its mesh names them and the filter lets it, else the model, else
/// nothing.
fn pick_table(document: &Document, root: &Node, filter: SelectionFilter) -> PickTable {
    let entries = nodes(root)
        .into_iter()
        .filter_map(|node| {
            ModelPick::Model(node.index).id().map(|pick| PickEntryVm {
                pick,
                target: None,
                click: match filter.models {
                    true => vec![select(document, Some(DesignItem::Model(node.path.clone())))],
                    false => Vec::new(),
                },
                body: node.node.mesh.as_ref().and_then(|mesh| mesh.geometry.clone()).map(|geometry| BodyVm {
                    geometry,
                    frame: placement_of(&node.frame),
                    owner: BodyOwner::Design { document: document.id, node: node.path.clone() },
                }),
            })
        })
        .collect();
    // A click on nothing selects nothing.
    PickTable { entries, miss: vec![select(document, None)] }
}

/// The page of a model of the Models library: its tree (the model, its Coordinates and the
/// models it is made of, each the same), its scene, and the panel of the node selected. A model that comes with the
/// app is read from its machine definition; its panels show it, and copy it to change it.
pub(super) fn vm(
    state: &AppState,
    document: &Document,
    model: &ModelInfo,
    memo: &mut DesignMemo,
) -> DesignVm {
    let node = &model.model.root;
    let design = &document.design;
    let selection = design.selection.as_ref();
    let choose = |item: DesignItem| SelectVm::new(vec![select(document, Some(item))]);
    let prefix = format!("design:{}", document.id.0);
    let query = design.search.trim().to_lowercase();
    let input = TreeInput { prefix: &prefix, query: &query, selection, select: &choose };
    // Each model's Coordinates end with Add Point, for a model of the user's own.
    let add = |path: &NodePath| design_inspector::add_point(state, model, path);
    // Each point's row ends with Remove, on hover and in its menu, for a model of the user's own.
    let remove =
        |path: &NodePath, id: &str, name: &str| design_inspector::remove_point(state, model, path, id, name);
    let offered = |path: &NodePath| design_inspector::model_edits(state, model, path);
    let edits = model_tree::Edits { add: &add, remove: &remove, model: &offered };
    let mut tree = model_tree::model_node(&model.name, node, &NodePath::root(), &input, &edits, false);
    // A model that comes with the app is copied from its row; one of the user's own is deleted
    // from it.
    if let (TreeNodeVm::Item(row), Some(copy)) = (&mut tree, design_inspector::copy_model(state, model)) {
        let row = Arc::make_mut(row);
        row.menu = vec![MenuEntryVm::action(ActionVm { icon: None, ..copy.clone() })];
        row.actions = vec![TreeActionVm::Action(copy)];
    }
    if let (TreeNodeVm::Item(row), false) = (&mut tree, model.bundled) {
        let row = Arc::make_mut(row);
        let ask = Dialog::ConfirmRemoveModel { id: model.id.clone(), name: model.name.clone() };
        let delete =
            action(state, format!("Delete {}", model.name), Command::Shell(ShellCmd::OpenDialog(ask)))
                .with_icon(IconId::Trash2);
        row.menu.extend([
            MenuEntryVm::Separator,
            MenuEntryVm::action(ActionVm { label: "Delete".to_owned(), icon: None, ..delete.clone() }),
        ]);
        row.actions.push(TreeActionVm::Action(delete));
    }
    let highlight = selection.and_then(|item| model_pick(node, item));
    let id = ViewportId::Document(document.id);
    let picks = Arc::new(pick_table(document, node, state.view.selection_filter));
    let mesh = |model: &openspindle_ports::ModelRef| state.mesh(model).cloned();
    // Each model in its material (its own, else its nearest parent's, else the model's), else in
    // its meshes' own colours over its file's colour.
    let appearance = model
        .appearance
        .as_deref()
        .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
        .map_or_else(Finish::default, |colour| Finish::matte(Rgb::hex(colour), 1.0));
    let library = state.libraries.materials.as_deref();
    let finish = |path: &NodePath| {
        let material = match model.model.material_at(path) {
            Some(MaterialRef::Model(id)) => model.model.own_material(id),
            Some(MaterialRef::Library(id)) => library.and_then(|library| library.material(id)),
            None => None,
        };
        match material {
            Some(material) => ModelFinish { finish: Finish::material(material), own_colours: false },
            None => ModelFinish { finish: appearance, own_colours: true },
        }
    };
    let scene_input = ModelSceneInput {
        node,
        finish: &finish,
        mesh: &mesh,
        grid: Visibilities::of(&state.view.visibility).grid,
        highlight,
    };
    let scene = model_scene(&scene_input, &mut memo.scene);
    let framed = model.bounds.unwrap_or_else(|| fitted(node));
    // A point picked for, else plain selection with the face, edge or vertex selected.
    let entity = selection.and_then(|item| selected_entity(node, item));
    let filter = state.view.selection_filter;
    let chosen = super::picking::design(document, model, &picks)
        .unwrap_or_else(|| super::selection::design(filter, &scene, &picks, entity));
    let viewport =
        super::viewport::design(state, id, &scene, framed, picks, highlight.and_then(ModelPick::id), chosen);
    DesignVm {
        document: document.id,
        tree: TreeVm::new(
            TextFieldVm::search(
                "Search models and points",
                design.search.clone(),
                TextTarget::DesignSearch(document.id),
            )
            .with_placeholder("Search models and points"),
            vec![tree],
        ),
        panel: design_inspector::panel(
            state,
            model,
            selection,
            super::picking::design_button(state, document),
        ),
        viewport,
        moving: moving(state, document, model),
    }
}

/// Why `item` cannot be moved; None for a part below the root of a model of the user's own.
fn unmovable(model: &ModelInfo, item: Option<&DesignItem>) -> Option<&'static str> {
    match item {
        Some(DesignItem::Model(path)) if path.is_root() => Some("The model itself has no joint to move."),
        Some(DesignItem::Model(_)) if model.bundled => Some(design_inspector::COPY_FIRST),
        Some(DesignItem::Model(_)) => None,
        _ => Some("Select a model to move it."),
    }
}

/// The Move tool (M): drags in the view change the Offset of the joint of the part selected, as
/// the panel's fields do.
fn moving(state: &AppState, document: &Document, model: &ModelInfo) -> DesignMoveVm {
    let design = &document.design;
    let refusal = unmovable(model, design.selection.as_ref());
    let on = design.moving && refusal.is_none();
    let command =
        |on: bool| Command::Shell(ShellCmd::Design { document: document.id, cmd: DesignCmd::Move(on) });
    let tool = action(state, "Move (M)", command(!on))
        .with_icon(IconId::Move)
        .with_tooltip("Drag the selected model in the view, or press X, Y or Z to keep a move to one axis.")
        .with_pressed(on)
        .refused_for(refusal);
    let target = design.selection.as_ref().filter(|_| on).and_then(|item| match item {
        DesignItem::Model(path) => move_target(model, path),
        _ => None,
    });
    DesignMoveVm { tool, target, end: command(false) }
}

/// The part at `path` as Move works on it.
fn move_target(info: &ModelInfo, path: &NodePath) -> Option<DesignMoveTarget> {
    let all = nodes(&info.model.root);
    let at = all.iter().find(|node| node.path == *path)?;
    let parent = path.parent()?;
    let parent = all.iter().find(|node| node.path == parent)?;
    // The part's box and those of the parts below it, in the part's own frame.
    let to_part = at.frame.inverse();
    let (mut min, mut max) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
    let mut grab = Vec::new();
    for below in all.iter().filter(|node| node.path.starts_with(path)) {
        grab.extend(ModelPick::Model(below.index).id());
        let bounds = node_bounds(below.node);
        let (low, high) = (bounds.min, bounds.max);
        for corner in 0..8 {
            let pick = |axis: usize, bit: usize| if corner & bit == 0 { low[axis] } else { high[axis] };
            let point = glam::Vec3::new(pick(0, 1) as f32, pick(1, 2) as f32, pick(2, 4) as f32);
            let local = (to_part * below.frame).transform_point3(point);
            min = min.min(local);
            max = max.max(local);
        }
    }
    let corners = std::array::from_fn(|corner| {
        let pick = |axis: usize, bit: usize| if corner & bit == 0 { min[axis] } else { max[axis] };
        let world = at.frame.transform_point3(glam::Vec3::new(pick(0, 1), pick(1, 2), pick(2, 4)));
        [f64::from(world.x), f64::from(world.y), f64::from(world.z)]
    });
    let axes = |column: glam::Vec3| [f64::from(column.x), f64::from(column.y), f64::from(column.z)];
    let parent_axes =
        [parent.frame.x_axis.truncate(), parent.frame.y_axis.truncate(), parent.frame.z_axis.truncate()]
            .map(axes);
    Some(DesignMoveTarget {
        hint: "Drag it to move it, in X and Y; X, Y or Z keep a move to one axis. Esc when done.".to_owned(),
        name: at.node.name.clone(),
        grab,
        corners,
        parent_axes,
        model: info.id.clone(),
        offset: at.node.transform.origin,
        path: path.clone(),
    })
}
