//! Selecting in a 3D view, one way in every view and for every purpose: what a click may select
//! there (`SelectKinds`, the points and edges a purpose offers, its paths), and what selecting
//! does (`SelectOn`). Plain selection selects models, toolpaths and flags, and faces, edges and
//! vertices as the Selection Filters let it; a purpose that takes a point (moving the probe,
//! a probing's start, a point of a model) takes the points of what is under the pointer
//! (`Geometry::points_of`) and those it offers; others take what they offer or a path. The view
//! finds what is under the pointer (`Found`), strokes it, and sends what this says.

use std::sync::Arc;

use openspindle_app::{
    Command, DesignCmd, DesignItem, DocumentId, PickHit, PickHover, PrepareCmd, SetupEntity, ShellCmd,
    ViewCmd, ViewportId,
};
use openspindle_ports::composition::PointRole;
use openspindle_ports::composition::{
    Entity, Frame3, Geometry, GeometryRef, Model, ModelEdit, NodePath, NodeRef,
};
use openspindle_ports::{Edit, OperationParts, SetupId, ToolpathData};
use openspindle_scene::PickId;

use super::ReadingVm;
use super::design::{frame_of, model_edit};

/// What a click in a 3D view may select, what selecting it does, and what is selected.
#[derive(Clone, Debug)]
pub struct SelectionVm {
    pub kinds: SelectKinds,
    /// The points it offers to select, in the scene, marked over the view.
    pub points: Vec<PickPointVm>,
    /// The edges it offers to select, in the scene.
    pub edges: Vec<PickEdgeVm>,
    /// An operation's paths, while its paths are selected and its toolpath is ready.
    pub paths: Option<PickPathsVm>,
    /// The solids whose points it takes, by their pick ids; None for any with a body.
    pub anchors: Option<Vec<PickId>>,
    /// The face, edge or vertex selected, stroked in the selection's colour.
    pub selected: Option<SelectedVm>,
    /// What is selected and its measures, in the view's corner.
    pub readout: Option<SelectionReadoutVm>,
    /// The cursor over what a click would select.
    pub cursor: PickCursor,
    /// The card under the view while a purpose selects: what for, and what a click does.
    pub card: Option<SelectCardVm>,
    /// Ends the purpose (Escape); None for plain selection.
    pub end: Option<Command>,
    pub(crate) on: SelectOn,
}

/// The kinds a click may select. Points are those of what is under the pointer: of a vertex, an
/// edge or a face of its body, else of its box; ⌘ keeps them while the pointer moves to one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectKinds {
    /// A model, a toolpath or a flag as a whole, as the pick table names it.
    pub whole: bool,
    pub faces: bool,
    pub edges: bool,
    pub vertices: bool,
    pub points: bool,
}

/// A face, an edge or a vertex selected, by its solid's pick id.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectedVm {
    pub pick: PickId,
    pub entity: Entity,
}

/// What is selected ("Face") and its measures ("Area", "Diameter"; a vertex's X, Y and Z).
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionReadoutVm {
    pub title: String,
    pub readings: Vec<ReadingVm>,
}

/// The card under a view while a purpose selects.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectCardVm {
    pub title: String,
    pub hint: String,
}

/// The cursor over what a click would select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickCursor {
    /// The view's own.
    #[default]
    Default,
    /// A point is taken.
    Crosshair,
    /// Something is taken whole.
    PointingHand,
}

/// What a solid's body is of: a model's node in its document, or a node of a setup. A click on
/// one of its faces, edges or vertices selects that there.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyVm {
    pub geometry: Arc<Geometry>,
    /// Where the body's frame (its node's) is in the scene.
    pub frame: Frame3,
    pub owner: BodyOwner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BodyOwner {
    Design { document: DocumentId, node: NodePath },
    Setup { setup: SetupId, node: NodeRef },
}

/// What selecting does.
#[derive(Clone, Debug)]
pub(crate) enum SelectOn {
    /// Selects it: a whole as its pick table entry says, a face, an edge or a vertex as its
    /// body's owner does.
    Select,
    /// The app's picking on a setup (`PrepareCmd::PickAt`), in its table coordinates: the scene's,
    /// in the setup's layout root frame (where the setup is drawn).
    Setup { root: Frame3 },
    /// A point of a model in its document: moves it there, in its part's frame (the scene is the
    /// model's own frame), keeping the model again, and ends picking.
    ModelPoint { document: DocumentId, model: Box<Model>, holder: NodePath, point: String },
    /// A point of a model an occurrence of a setup is of: moves it there, in its node's frame
    /// (`frame`, the node's place in the scene), and ends picking.
    UseModelPoint { frame: Frame3, model: String, holder: NodePath, point: String },
}

/// An edge offered to select, in the scene, with its name ("Stock · front").
#[derive(Clone, Debug, PartialEq)]
pub struct PickEdgeVm {
    /// What selecting it sends: its index in the setup's assembly edges, flattened, or in the
    /// operation's reference targets.
    pub index: u32,
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub label: String,
}

/// A point offered to select: an outside or inside corner, a hole or a centre, a point of the
/// setup.
#[derive(Clone, Debug, PartialEq)]
pub struct PickPointVm {
    /// Its index among what is offered: what selecting it sends.
    pub index: u32,
    /// Where it is in the scene.
    pub position: [f64; 3],
    /// What hovering it says: "Stock · back-right corner", where it is under that.
    pub text: String,
    /// Where it is in its setup's table coordinates, as selecting it sends it.
    pub(crate) table: [f64; 3],
}

/// An operation's paths as selecting tests them: they lie in its setup's work XY plane, lifted
/// as its toolpath is drawn.
#[derive(Clone, Debug)]
pub struct PickPathsVm {
    pub(crate) data: Arc<ToolpathData>,
    /// Its index into `data.parts`.
    pub(crate) index: usize,
    /// The work coordinate system in the scene, lifted as the toolpath is drawn: program X and Y
    /// are along its axes, and the paths lie in its XY plane.
    pub wcs: Frame3,
}

impl PickPathsVm {
    /// The operation's paths, in program coordinates.
    pub fn parts(&self) -> Option<&OperationParts> {
        self.data.parts.get(self.index)
    }

    /// What hovering path `index` says: "Path 3", "Path 3 (suppressed)".
    pub fn label(&self, index: usize) -> String {
        let suppressed = self.parts().and_then(|parts| parts.suppressed.get(index)).copied().unwrap_or(false);
        match suppressed {
            true => format!("Path {} (suppressed)", index + 1),
            false => format!("Path {}", index + 1),
        }
    }
}

/// What the points under the pointer are of: a vertex, an edge or a face of a solid's body, or
/// the solid whole (its box).
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    /// An index into `Scene::solids`.
    pub solid: usize,
    pub pick: PickId,
    pub entity: Option<Entity>,
}

/// What a click would select.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// A model, a toolpath's move or a flag, whole.
    Whole(PickHit),
    /// A face, an edge or a vertex of the body of the solid `solid`.
    Entity { solid: usize, pick: PickId, entity: Entity },
    /// A point of what `anchor` is, at `at` in the scene.
    Point { anchor: Anchor, at: [f64; 3], role: PointRole },
    /// A point offered (`SelectionVm::points`), by its index there.
    Offered(usize),
    /// An edge offered (`SelectionVm::edges`), by its index there.
    OfferedEdge(usize),
    /// The path `index`, under the point `at` where the paths lie.
    Path { index: u32, at: [f64; 3] },
}

impl SelectionVm {
    /// Plain selection of `kinds`.
    pub(crate) fn select(kinds: SelectKinds) -> Self {
        Self {
            kinds,
            points: Vec::new(),
            edges: Vec::new(),
            paths: None,
            anchors: None,
            selected: None,
            readout: None,
            cursor: PickCursor::Default,
            card: None,
            end: None,
            on: SelectOn::Select,
        }
    }

    /// Whether a purpose selects, rather than plain selection.
    pub fn purposed(&self) -> bool {
        !matches!(self.on, SelectOn::Select)
    }

    /// What selecting `found` in `viewport` sends; `picks` names the wholes and the bodies.
    pub fn click(
        &self,
        viewport: ViewportId,
        picks: &super::PickTable,
        found: Option<&Found>,
    ) -> Vec<Command> {
        let Some(found) = found else { return picks.miss.clone() };
        match (&self.on, found) {
            (SelectOn::Select, Found::Whole(hit)) => {
                picks.get(hit.pick).map(|entry| entry.click.clone()).unwrap_or_default()
            }
            (SelectOn::Select, Found::Entity { pick, entity, .. }) => {
                let Some(body) = picks.get(*pick).and_then(|entry| entry.body.as_ref()) else {
                    return Vec::new();
                };
                body.select(entity.clone())
            }
            (SelectOn::Select, _) => Vec::new(),
            (SelectOn::Setup { root }, found) => {
                let Some((point, index, target)) = self.table_pick(root, found) else { return Vec::new() };
                vec![Command::Prepare(PrepareCmd::PickAt { viewport, target, point, index })]
            }
            (SelectOn::ModelPoint { document, model, holder, point }, Found::Point { at, .. }) => {
                let end =
                    Command::Shell(ShellCmd::Design { document: *document, cmd: DesignCmd::Pick(false) });
                moved_point(model, holder, point, *at).into_iter().chain([end]).collect()
            }
            (SelectOn::UseModelPoint { frame, model, holder, point }, Found::Point { at, .. }) => {
                let edit = ModelEdit::MovePoint {
                    node: holder.clone(),
                    id: point.clone(),
                    at: in_frame(frame, *at),
                };
                vec![model_edit(model, edit), Command::Prepare(PrepareCmd::Pick(None))]
            }
            (SelectOn::ModelPoint { .. } | SelectOn::UseModelPoint { .. }, _) => Vec::new(),
        }
    }

    /// What the app hears of `found` under the pointer in `viewport`: a whole tinted, and on a
    /// setup's picking, where a click would pick.
    pub fn hover(&self, viewport: ViewportId, found: Option<&Found>) -> Vec<Command> {
        let whole = match found {
            Some(Found::Whole(hit)) => Some(*hit),
            _ => None,
        };
        let mut commands = vec![Command::View(ViewCmd::Hover { viewport, target: whole })];
        if let SelectOn::Setup { root } = &self.on {
            let hover = found
                .and_then(|found| self.table_pick(root, found))
                .map(|(point, index, _)| PickHover { point, index });
            commands.push(Command::Prepare(PrepareCmd::PickHover(hover)));
        }
        commands
    }

    /// What hovering `found` says beside the pointer: a point's role and where it is, an offered
    /// point's or edge's name, a path's; nothing for a whole, a face, an edge or a vertex, which
    /// their stroke shows.
    pub fn label(&self, found: &Found) -> Option<String> {
        match found {
            Found::Point { at, role, .. } => Some(format!("{}\n{}", role_label(*role), self.point_text(*at))),
            Found::Offered(index) => self.points.get(*index).map(|point| point.text.clone()),
            Found::OfferedEdge(index) => self.edges.get(*index).map(|edge| edge.label.clone()),
            Found::Path { index, .. } => self.paths.as_ref()?.label(usize::try_from(*index).ok()?).into(),
            Found::Whole(_) | Found::Entity { .. } => None,
        }
    }

    /// What `found` picks on a setup: where (its table coordinates), which (an offered point's,
    /// an offered edge's or a path's index) and the solid a point is of.
    fn table_pick(&self, root: &Frame3, found: &Found) -> Option<([f64; 3], Option<u32>, Option<PickHit>)> {
        match found {
            Found::Point { anchor, at, .. } => {
                let target = PickHit {
                    pick: anchor.pick,
                    toolpath: None,
                    move_index: None,
                    face: None,
                    edge: None,
                    edge_end: None,
                };
                Some((root.local(*at), None, Some(target)))
            }
            Found::Offered(index) => {
                let point = self.points.get(*index)?;
                Some((point.table, Some(point.index), None))
            }
            Found::OfferedEdge(index) => {
                let edge = self.edges.get(*index)?;
                let middle = [0, 1, 2].map(|axis| (edge.start[axis] + edge.end[axis]) / 2.0);
                Some((root.local(middle), Some(edge.index), None))
            }
            Found::Path { index, at } => Some((root.local(*at), Some(*index), None)),
            Found::Whole(_) | Found::Entity { .. } => None,
        }
    }

    /// Where a point at `scene` is, as hovering it says: on a setup, in its table coordinates;
    /// on a model, in its part's frame; else in the scene's.
    pub fn point_text(&self, scene: [f64; 3]) -> String {
        let [x, y, z] = match &self.on {
            SelectOn::Setup { root } => root.local(scene),
            SelectOn::ModelPoint { model, holder, .. } => in_part(model, holder, scene).unwrap_or(scene),
            SelectOn::UseModelPoint { frame, .. } => in_frame(frame, scene),
            SelectOn::Select => scene,
        };
        let mm = crate::format::measurement;
        format!("X {}, Y {}, Z {} mm", mm(x), mm(y), mm(z))
    }
}

impl BodyVm {
    /// Selecting `entity` of it, as its owner does.
    fn select(&self, entity: Entity) -> Vec<Command> {
        match &self.owner {
            BodyOwner::Design { document, node } => {
                let node = node.clone();
                let item = match entity {
                    Entity::Face(face) => Some(DesignItem::Face { node, face }),
                    Entity::Edge(edge) => Some(DesignItem::Edge { node, edge }),
                    Entity::Vertex(vertex) => Some(DesignItem::Vertex { node, vertex }),
                    Entity::Point(_) | Entity::Origin => None,
                };
                vec![Command::Shell(ShellCmd::Design { document: *document, cmd: DesignCmd::Select(item) })]
            }
            BodyOwner::Setup { setup, node } => vec![
                Command::Edit(Edit::SelectSetup(Some(setup.clone()))),
                Command::Prepare(PrepareCmd::SelectEntity(Some(SetupEntity {
                    setup: setup.clone(),
                    entity: GeometryRef::new(node, entity),
                }))),
            ],
        }
    }

    /// What of its body a pick at `face`, `edge` and `edge_end` is, as `kinds` lets a click
    /// select it: the vertex at that end of the edge, else the edge, else the face. With `any`,
    /// whatever it is, as the points under the pointer are of it.
    pub fn entity(&self, hit: &PickHit, kinds: SelectKinds, any: bool) -> Option<Entity> {
        let vertex = hit.edge.zip(hit.edge_end).and_then(|(edge, end)| {
            self.geometry.edges.get(edge as usize)?.vertices.get(end as usize).copied()
        });
        let vertex = vertex.filter(|_| any || kinds.vertices).map(Entity::Vertex);
        let edge = hit.edge.filter(|_| any || kinds.edges).map(Entity::Edge);
        let face = hit.face.filter(|_| any || kinds.faces).map(Entity::Face);
        vertex.or(edge).or(face)
    }
}

/// A point's role, as hovering it names it.
pub fn role_label(role: PointRole) -> &'static str {
    match role {
        PointRole::Vertex => "Vertex",
        PointRole::Midpoint => "Midpoint",
        PointRole::Center => "Center",
    }
}

/// A point of `model`'s frame in the frame of its part at `holder`, to the micrometre.
fn in_part(model: &Model, holder: &NodePath, at: [f64; 3]) -> Option<[f64; 3]> {
    Some(in_frame(&frame_of(&model.root, holder)?, at))
}

/// A point in `frame`, to the micrometre.
fn in_frame(frame: &Frame3, at: [f64; 3]) -> [f64; 3] {
    frame.local(at).map(|value| (value * 1e3).round() / 1e3 + 0.0)
}

/// `model` with its part at `holder`'s point `point` moved to `at` (in the model's frame).
fn moved_point(model: &Model, holder: &NodePath, point: &str, at: [f64; 3]) -> Option<Command> {
    let at = in_part(model, holder, at)?;
    let edit = ModelEdit::MovePoint { node: holder.clone(), id: point.to_owned(), at };
    Some(model_edit(&model.id, edit))
}
