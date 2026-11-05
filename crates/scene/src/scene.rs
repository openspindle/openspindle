//! What the viewer shows, as plain data in per-layer `Arc`s.

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};

use openspindle_mesh::{Aabb, MeshData, Rgba};

/// What a pick reports: the id of a solid, a toolpath or an overlay line, chosen by whoever
/// builds the scene.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PickId(pub u64);

/// A surface's look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finish {
    /// Its colour; the alpha is ignored (see `opacity`).
    pub colour: Rgba,
    pub metallic: f32,
    pub roughness: f32,
    /// 1 is opaque.
    pub opacity: f32,
    /// How strong a clear layer over it is (a varnish, a clear acrylic's face), 0 for none.
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    /// The light it gives off; black for none, the alpha ignored.
    pub emission: Rgba,
}

impl Default for Finish {
    fn default() -> Self {
        Self::plain(Rgba::hex(0xb8bec6), 0.0, 0.7)
    }
}

impl Finish {
    /// An opaque finish of `colour`, as metallic and rough as said, without clearcoat or emission.
    pub const fn plain(colour: Rgba, metallic: f32, roughness: f32) -> Self {
        Self {
            colour,
            metallic,
            roughness,
            opacity: 1.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.0,
            emission: Rgba::hex(0x000000),
        }
    }
}

/// A solid: a model's mesh once it is decoded, its box until then (or when it has none).
#[derive(Debug, Clone)]
pub struct Solid {
    /// The box that stands in for the mesh, in the model's own frame (as the mesh).
    pub fallback: Aabb,
    /// The decoded mesh in the model's own frame. The viewer uploads each `Arc` once, so one
    /// model shown many times shares one `Arc`.
    pub mesh: Option<Arc<MeshData>>,
    /// Where the model's frame goes in the scene.
    pub placement: Mat4,
    pub finish: Finish,
    /// Whether its edges are drawn in the edges style (the stock's are not: it shows its
    /// see-through faces only).
    pub edges: bool,
    /// Whether the mesh's parts are drawn in their own colours (`MeshData::parts`), the finish's
    /// metal, roughness and opacity applied; else, and for a part without a colour, in the
    /// finish's colour.
    pub own_colours: bool,
    pub pick: Option<PickId>,
    /// Whether a pick meets it through the see-through solids in front of it (a part, through
    /// the stock around it), rather than them.
    pub pick_through: bool,
}

impl Solid {
    /// What it covers in the scene: the mesh's bounds, else the fallback box, placed.
    pub fn bounds(&self) -> Aabb {
        let local = self.mesh.as_ref().map_or(self.fallback, |m| m.bounds);
        local.transformed(&self.placement)
    }
}

/// The kinds of moves the viewer tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveKind {
    Rapid,
    Feed,
    /// Drawn as feeds.
    Arc,
    Probe,
    /// A feed down into the material: a plunge, a ramp, a lead-in.
    Plunge,
    /// A feed up out of it: a lead-out, a lift.
    Retract,
    /// A feed at the lifted height between two cuts.
    Link,
}

/// What a cone marks: an end of an operation, or where a probe touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConeKind {
    /// Where its moves come down to cut: the cone points down at it.
    Entry,
    /// Where they leave: the cone stands on it, pointing up.
    Exit,
    /// Where a probe's search touches: the cone points at it along the search (`Cone::towards`).
    Touch,
}

/// A small cone where an operation's moves begin or end, as CAM programs mark them, or where a
/// probing operation touches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cone {
    /// In the toolpath's frame.
    pub at: [f32; 3],
    pub kind: ConeKind,
    /// The way a touch's cone points, a unit vector along its search; unused for the others.
    pub towards: [f32; 3],
}

impl Cone {
    /// An entry or exit cone at `at`.
    pub fn end(at: [f32; 3], kind: ConeKind) -> Self {
        Self { at, kind, towards: [0.0, 0.0, -1.0] }
    }
}

/// One program's moves, struct-of-arrays: index `i` of `from`, `to` and `kind` is move `i`,
/// as in the motion plan, so playback's move indices address them directly.
#[derive(Debug, Clone)]
pub struct Toolpath {
    /// Where the moves' frame (the program's work coordinates) goes in the scene.
    pub placement: Mat4,
    pub from: Arc<[[f32; 3]]>,
    pub to: Arc<[[f32; 3]]>,
    pub kind: Arc<[MoveKind]>,
    /// How strongly it is drawn, 0–1.
    pub opacity: f32,
    /// How strongly it is drawn while it is picked in the view (`LiveOverlay::highlight`), and
    /// its selected ranges (`Scene::ranges`), 0–1: selection shows only as this, never wider.
    pub selected_opacity: f32,
    pub pick: Option<PickId>,
    /// Its operations' entry and exit cones.
    pub cones: Arc<[Cone]>,
}

impl Toolpath {
    /// How many moves it has: the shortest of its arrays.
    pub fn len(&self) -> usize {
        self.from.len().min(self.to.len()).min(self.kind.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Move `i`'s ends in the scene.
    pub fn ends(&self, i: usize) -> Option<(Vec3, Vec3)> {
        let (from, to) = (self.from.get(i)?, self.to.get(i)?);
        let p = |v: &[f32; 3]| self.placement.transform_point3(Vec3::from_array(*v));
        Some((p(from), p(to)))
    }

    /// The box around its moves in the scene, the rapids only with `show_rapids`.
    pub fn bounds(&self, show_rapids: bool) -> Option<Aabb> {
        let local = (0..self.len())
            .filter(|&i| show_rapids || self.kind[i] != MoveKind::Rapid)
            .flat_map(|i| [Vec3::from_array(self.from[i]), Vec3::from_array(self.to[i])]);
        Aabb::of_points(local).map(|b| b.transformed(&self.placement))
    }
}

/// How an overlay line is drawn: a role the theme colours, or a colour of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineStyle {
    AxisX,
    AxisY,
    AxisZ,
    /// The outline of a region something is limited to.
    Bounds,
    /// A box or setup outline.
    Outline,
    /// What is selected.
    Selection,
    /// What a click would select.
    Hover,
    /// Where something is sampled.
    Sample,
    /// Where something is touched.
    Contact,
    /// What is left out.
    Suppressed,
    Error,
    Warning,
    /// The border of a point mark that is not selected.
    PointBorder,
    Custom(Rgba),
}

/// A line drawn over everything (the work origin's axes, outlines).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: Vec3,
    pub end: Vec3,
    pub style: LineStyle,
    pub pick: Option<PickId>,
}

/// How a mark is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkShape {
    /// A dot lying face up in a half-opaque border: the border reaches `radius` (millimetres),
    /// the dot 0.3 of it.
    Dot { radius: f32 },
    /// A ring lying face up, from 1.3 to 1.7 times `radius` (millimetres).
    Ring { radius: f32 },
    /// A point, as CAD programs mark one: facing the view and the same small size on screen at
    /// every zoom, a white disc in a border of the style's colour.
    Point,
}

/// When a mark shows against the playback of a toolpath (an index into `Scene::toolpaths`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Shown {
    #[default]
    Always,
    /// Without a playback of `toolpath`, and once its playback is at move `at` or past it.
    From { toolpath: usize, at: u32 },
    /// Only while the playback of `toolpath` is at moves `[from, until)`.
    During { toolpath: usize, from: u32, until: u32 },
}

/// A marker at a place, drawn over everything: a probe sample or where a touch-off touches (a
/// dot or a ring lying face up), or a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub centre: Vec3,
    pub shape: MarkShape,
    pub style: LineStyle,
    /// 0–1, times the style's colour's own.
    pub opacity: f32,
    pub shown: Shown,
}

/// A range of a toolpath's moves drawn wide over everything, as selected (the probe's moves in
/// its own colour); during its playback, only the made ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PathRange {
    /// An index into `Scene::toolpaths`.
    pub toolpath: usize,
    /// Moves `[start, end)`.
    pub start: u32,
    pub end: u32,
}

/// Text drawn over the view where a point is (the work origin's axis letters, a selected
/// coordinate's name), in a style's colour. The viewer leaves it to whoever draws over it.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub at: Vec3,
    pub text: std::borrow::Cow<'static, str>,
    pub style: LineStyle,
    /// A point's name: starting at `at` (beside its mark) at the view's text size. Otherwise a
    /// letter centred on `at`, sized in the scene.
    pub beside: bool,
}

/// Which part of a tool a solid is, which decides its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolPart {
    /// What cuts (a probe's ball): the cut colour.
    Flutes,
    /// The rest: the palette's tool shaft.
    Shaft,
    /// A tool's own model (a GLB): drawn in the colours of its materials.
    Model,
}

/// A part of a tool model, in the tool's frame: its tip at the origin, its axis along +Z.
#[derive(Debug, Clone)]
pub struct ToolSolid {
    /// Uploaded once per `Arc`, as solids' meshes are.
    pub mesh: Arc<MeshData>,
    pub part: ToolPart,
}

/// A tool standing where a toolpath begins, as Prepare shows the selected operations' and
/// toolpaths' tools: `count` of `Scene::tools` from `first`, its tip at `at` (in the scene),
/// or just above the entry cone there when `over_cone`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StandingTool {
    pub first: u32,
    pub count: u32,
    pub at: Vec3,
    pub over_cone: bool,
}

/// The grid under the bed, as CAD and CAM programs draw it: its lines at its floor, their
/// spacing chosen by the zoom, running on well past `area` and fading out, the X and Y axes
/// through `origin`. The default draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Grid {
    /// What the grid is laid out under (the beds, else the setups): its floor is the grid's
    /// height, and a zoom to fit an empty scene frames it.
    pub area: Aabb,
    /// Where the lines are counted from and the X and Y axes cross (the plane's height is
    /// `area`'s floor).
    pub origin: Vec2,
    /// Whether it is drawn (the views' Visibility); hidden, `area` still frames an empty scene.
    pub shown: bool,
    /// How strongly its lines are drawn, 0–1, times the palette's own.
    pub opacity: f32,
}

/// Everything the viewer draws but the per-frame values, one `Arc` a layer. Hand back the same
/// `Arc` for a layer that did not change: the viewer rebuilds a layer only when its `Arc` is new.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub grid: Arc<Grid>,
    pub solids: Arc<Vec<Solid>>,
    pub toolpaths: Arc<Vec<Toolpath>>,
    /// Lines drawn over everything.
    pub overlays: Arc<Vec<Segment>>,
    /// Markers drawn over everything.
    pub marks: Arc<Vec<Mark>>,
    /// Selected move ranges.
    pub ranges: Arc<Vec<PathRange>>,
    /// The suppressed paths (parts) of operations that run, such as a PCB operation's, left out
    /// of the programs: drawn faint under the toolpaths, rapids never, always, so that picking
    /// paths can find them to run again. Not picked themselves; whole suppressed operations are
    /// in `suppressed`.
    pub ghosts: Arc<Vec<Toolpath>>,
    /// Whole suppressed operations, also left out of the programs: drawn only while selected, as
    /// toolpaths are, at their opacity. Never picked: neither `pick_with` nor the viewer's id
    /// pass sees them.
    pub suppressed: Arc<Vec<Toolpath>>,
    /// Text over the view.
    pub labels: Arc<Vec<Label>>,
    /// The tool models playback can show (`LiveOverlay::tool`).
    pub tools: Arc<Vec<ToolSolid>>,
    /// The tools standing at the selected toolpaths' entries (`StandingTool`), drawn as the
    /// live tool is; never picked.
    pub standing: Arc<Vec<StandingTool>>,
}

impl Scene {
    /// What a zoom to fit frames: the solids, overlays and toolpaths (their rapids only with
    /// `show_rapids`), else the grid's area; `None` for an empty scene.
    pub fn bounds(&self, show_rapids: bool) -> Option<Aabb> {
        let solids = self.solids.iter().map(Solid::bounds);
        let paths = self.toolpaths.iter().filter_map(|t| t.bounds(show_rapids));
        let lines = Aabb::of_points(self.overlays.iter().flat_map(|s| [s.start, s.end]));
        let grid = self.grid.area.is_valid().then_some(self.grid.area);
        solids.chain(paths).chain(lines).filter(Aabb::is_valid).reduce(Aabb::union).or(grid)
    }
}
