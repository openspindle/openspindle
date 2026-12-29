//! The viewer's scene, built from the workspace outline: setups packed along X, each with the
//! nodes its composition resolves (the machine's bed, fixtures, stock, part), its toolpath at its
//! work coordinate system, and its overlays. Pure and memoised per layer: an unchanged layer
//! comes back as the same `Arc`, so the viewer never rebuilds it.
//!
//! Everything comes from the outline and the setups' own bounds; nothing here knows a machine.
//!
//! This module keeps the memo and puts the layers together. The setups are packed by
//! `layout.rs`, each with a layout root frame and its work coordinate system, read once; every
//! solid comes from one walk over the setup's nodes (`nodes.rs`, `solids.rs`), each occurrence with
//! one pick (`picks.rs`). The other layers are built by their own files: the toolpaths
//! (`paths.rs`) and the overlay segments, which every overlay file adds to (`base.rs`,
//! `markers.rs`, `probe.rs`); the probe markers (`probe.rs`) and the anchors
//! (`setup_markers.rs`), the ghosts,
//! selected suppressed operations, selected ranges and labels (`overlays.rs`), the tool models
//! (`tool_model.rs`), the tools standing at the selected toolpaths' entries (`standing.rs`) and
//! the selected item's Origin (`origins.rs`). One model on its own is a scene of its own
//! (`model.rs`).

mod base;
mod convert;
mod coordinate;
mod layout;
pub(crate) mod markers;
mod model;
mod model_picture;
mod nodes;
mod origins;
mod overlays;
mod paths;
mod picking;
mod picks;
mod picture_look;
mod probe;
mod setup_markers;
mod setup_picture;
mod solids;
mod standing;
pub(crate) mod strategy;
pub(crate) mod tool_model;
mod visibility;

use std::collections::HashMap;
use std::sync::Arc;

use openspindle_mesh::MeshData;
use openspindle_ports::composition::MaterialLibrary;
use openspindle_ports::{
    BoundingBox, ItemRef, ModelRef, Outline, SetupId, SetupOutline, ToolpathData, Visibility,
};
use openspindle_scene::{self as scene, Grid, Label, Mark, PathRange, Scene, Segment, Solid, StandingTool};

pub use convert::frame_matrix;
pub use coordinate::CoordinateMark;
pub use layout::{SETUP_GAP, SetupLayout};
pub(crate) use model::placement_of;
pub use model::{ModelFinish, ModelPick, ModelSceneInput, ModelSceneMemo, model_scene, node_bounds, nodes};
pub use model_picture::model_picture;
pub(crate) use nodes::{use_bounds, wcs};
pub use picking::PickingInput;
pub use picks::{ScenePick, ScenePicks};
pub use picture_look::{PictureLooks, picture_look};
pub use setup_picture::setup_picture;
pub(crate) use tool_model::{live, machine_tool};
pub use visibility::{SEMI_OPACITY, Visibilities};

use convert::{arc_id, mesh_id};
use layout::{grid_around, grid_of, grid_origin, refresh_layout};
use nodes::drawn;
use paths::{PathCache, build_toolpaths, dimmed, refresh_paths};
use solids::{build_solids, shown};

/// Toolpaths are drawn this far above where they are, so they show over the stock's top.
pub const PATH_DISPLAY_LIFT: f64 = 0.6;
/// The work origin's axis lines, millimetres.
pub const WORK_AXIS_LENGTH: f64 = 16.0;

/// Where the scene's mutable inputs come from: the app's ready toolpath slots and decoded models.
pub trait SceneSources {
    /// The setup's ready toolpath, if any.
    fn toolpath(&self, plate: &SetupId) -> Option<&Arc<ToolpathData>>;
    /// The model's decoded mesh, once it is ready: the app's single `Arc` for the key.
    fn mesh(&self, key: &ModelRef) -> Option<&Arc<MeshData>>;
    /// Whether the views hide the item.
    fn hidden(&self, item: &ItemRef) -> bool;
    /// Whether the views hide nothing at all, so no item needs asking about.
    fn hides_nothing(&self) -> bool;
    /// What each kind of thing shows as (the views' Visibility, Auto resolved).
    fn visibility(&self) -> Visibilities;
    /// The Materials library, which nodes drawn in one of its materials are drawn by; None
    /// before it is read.
    fn materials(&self) -> Option<&Arc<MaterialLibrary>>;
}

/// Whether a setup's paths are left out: the views hide toolpaths, or every one of its
/// operations is hidden. A setup with some operations hidden leaves out their moves
/// (`paths::without_hidden`).
fn paths_hidden(plate: &SetupOutline, sources: &dyn SceneSources) -> bool {
    if sources.visibility().toolpaths == Visibility::Hide {
        return true;
    }
    !sources.hides_nothing()
        && !plate.operations.is_empty()
        && plate.operations.iter().all(|op| {
            sources.hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: op.id.clone() })
        })
}

/// What a scene is built from.
pub struct SceneInput<'a> {
    pub outline: &'a Arc<Outline>,
    pub sources: &'a dyn SceneSources,
    /// The setup whose paths are drawn at full strength.
    pub active: Option<&'a SetupId>,
    /// The setup outlined as selected.
    pub selected: Option<&'a SetupId>,
    /// What is selected besides the setup: its operations' and sections' moves are drawn at
    /// the selected opacity, and selected suppressed operations shown.
    pub selection: &'a [ItemRef],
    /// What is picked in the Prepare view and what a click would pick, highlighted.
    pub picking: Option<PickingInput>,
    /// Whether the selected toolpaths' tools stand at their entries (the Prepare view only).
    pub standing_tools: bool,
    /// The probe of an interactive flow, as its setup number and library tool id, drawn where the
    /// machine holds it though no setup's table does yet.
    pub flow_tool: Option<(i64, &'a str)>,
    /// The coordinates the tree shows, marked on their setups' beds (the Prepare view only).
    pub coordinates: Vec<CoordinateMark>,
    /// Whether toolpaths leave out their travel outside their operations' entry and exit cones
    /// (the Prepare view; the Job view shows all of it).
    pub trim_travel: bool,
    /// The one toolpath the scene draws, if any.
    pub toolpath: ShownToolpath,
}

/// The one toolpath a scene draws: an operation's moves (the operation selected in Prepare), a
/// setup's whole program (the Job view, an interactive flow's preview), or none.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ShownToolpath {
    #[default]
    None,
    Setup(SetupId),
    Operation(SetupId, openspindle_ports::OperationId),
}

impl ShownToolpath {
    fn setup(&self) -> Option<&SetupId> {
        match self {
            Self::None => None,
            Self::Setup(plate) | Self::Operation(plate, _) => Some(plate),
        }
    }
}

/// What the grid is built from: the layout revision, the setup whose work origin it goes
/// through, and how it shows.
type GridKey = (usize, u64, Option<usize>, Visibility);

/// The last scene and each layer's inputs, so unchanged layers are handed back as they were.
#[derive(Default)]
pub struct SceneMemo {
    /// Held so its address identifies it (no reuse while held).
    outline: Option<Arc<Outline>>,
    paths: HashMap<SetupId, PathCache>,
    layout: Vec<SetupLayout>,
    layout_scratch: Vec<SetupLayout>,
    layout_revision: u64,
    /// Each setup's toolpath identity in outline order (0 for none); the path cache holds them.
    path_ids: Vec<usize>,
    path_ids_scratch: Vec<usize>,
    /// Each solid's mesh identity in build order (0 for none); the solids layer holds them.
    mesh_ids: Vec<usize>,
    mesh_ids_scratch: Vec<usize>,
    /// Per setup: whether its stock and each fixture show.
    solids_shown: Vec<bool>,
    solids_shown_scratch: Vec<bool>,
    /// Per setup: whether its paths show.
    paths_shown: Vec<bool>,
    paths_shown_scratch: Vec<bool>,
    /// The setups whose toolpath the last scene has, in `Scene::toolpaths` order, each with the
    /// index in its setup's moves of the first move it draws.
    toolpath_plates: Vec<(SetupId, usize)>,
    /// The grid, and what it was built for.
    grid: Option<(GridKey, Arc<Grid>)>,
    picks: Option<(PicksKey, Arc<ScenePicks>)>,
    solids: Option<(SolidsKey, Arc<Vec<Solid>>)>,
    toolpaths: Option<(PathsKey, Arc<Vec<scene::Toolpath>>)>,
    overlays: Option<(OverlaysKey, Arc<Vec<Segment>>)>,
    /// Per setup: whether each of its operations shows.
    ops_shown: Vec<bool>,
    ops_shown_scratch: Vec<bool>,
    marks: Option<(MarksKey, Arc<Vec<Mark>>)>,
    ranges: Option<(RangesKey, Arc<Vec<PathRange>>)>,
    /// The toolpaths with those that have selected moves dimmed, and the toolpaths and ranges
    /// they were made from.
    dimmed: Option<(DimmedKey, Arc<Vec<scene::Toolpath>>)>,
    ghosts: Option<(OverlaysKey, Arc<Vec<scene::Toolpath>>)>,
    suppressed: Option<(SuppressedKey, Arc<Vec<scene::Toolpath>>)>,
    ghost_kinds: overlays::GhostCache,
    /// Keyed by the outline and the layout's revision.
    labels: Option<(LabelsKey, Arc<Vec<Label>>)>,
    tools: tool_model::ToolMemo,
    standing: Option<(StandingKey, Arc<Vec<StandingTool>>)>,
    picking: picking::PickingMemo,
    coordinate: coordinate::CoordinateMemo,
    origins: origins::OriginsMemo,
    scene: Option<Arc<Scene>>,
}

impl std::fmt::Debug for SceneMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneMemo")
            .field("layout_revision", &self.layout_revision)
            .field("setups", &self.layout.len())
            .finish_non_exhaustive()
    }
}

/// What the pick table is made from: the outline and each setup's flag count.
#[derive(Clone, PartialEq)]
struct PicksKey {
    outline: usize,
    flags: Vec<usize>,
}

#[derive(Clone, PartialEq)]
struct SolidsKey {
    outline: usize,
    layout: u64,
    meshes: Vec<usize>,
    shown: Vec<bool>,
    visibility: Visibilities,
    /// Held, so that its address is not reused while it is the key.
    materials: Option<Arc<MaterialLibrary>>,
}

#[derive(Clone, PartialEq)]
struct PathsKey {
    toolpath: ShownToolpath,
    outline: usize,
    layout: u64,
    paths: Vec<usize>,
    shown: Vec<bool>,
    active: Option<SetupId>,
    visibility: Visibility,
    trim: bool,
    ops_shown: Vec<bool>,
}

#[derive(Clone, PartialEq)]
struct OverlaysKey {
    outline: usize,
    layout: u64,
    paths: Vec<usize>,
    shown: Vec<bool>,
    ops_shown: Vec<bool>,
    selected: Option<SetupId>,
}

#[derive(Clone, PartialEq)]
struct MarksKey {
    outline: usize,
    layout: u64,
    paths: Vec<usize>,
    shown: Vec<bool>,
    ops_shown: Vec<bool>,
    active: Option<SetupId>,
}

type LabelsKey = (usize, u64);

/// What the standing tools are built from: whether they show, the outline, layout and plans,
/// what shows, the selection and the tools layer (as its address).
#[derive(Clone, PartialEq)]
struct StandingKey {
    on: bool,
    outline: usize,
    layout: u64,
    paths: Vec<usize>,
    shown: Vec<bool>,
    ops_shown: Vec<bool>,
    selection: Vec<ItemRef>,
    tools: usize,
    toolpaths: Visibility,
}

/// Held, so that neither address is reused while it is the key.
type DimmedKey = (Arc<Vec<scene::Toolpath>>, Arc<Vec<PathRange>>);

#[derive(Clone, PartialEq)]
struct SuppressedKey {
    outline: usize,
    layout: u64,
    paths: Vec<usize>,
    ops_shown: Vec<bool>,
    selection: Vec<ItemRef>,
    toolpaths: Visibility,
}

#[derive(Clone, PartialEq)]
struct RangesKey {
    outline: usize,
    paths: Vec<usize>,
    shown: Vec<bool>,
    selection: Vec<ItemRef>,
    placed: Vec<(SetupId, usize)>,
}

/// The layer in `slot` when its key is still `current`, else the one `build` makes, kept with
/// the key `key` makes (made only then).
fn memoised<K, T>(
    slot: &mut Option<(K, Arc<T>)>,
    current: impl Fn(&K) -> bool,
    key: impl FnOnce() -> K,
    build: impl FnOnce() -> T,
) -> Arc<T> {
    if let Some((held, layer)) = slot
        && current(held)
    {
        return Arc::clone(layer);
    }
    let layer = Arc::new(build());
    *slot = Some((key(), Arc::clone(&layer)));
    layer
}

impl SceneMemo {
    /// How the setups are packed in the last scene built, in outline order.
    pub fn layout(&self) -> &[SetupLayout] {
        &self.layout
    }

    /// The picks of the last scene built: what each pick id in it is of.
    pub fn picks(&self) -> Arc<ScenePicks> {
        self.picks.as_ref().map(|(_, picks)| Arc::clone(picks)).unwrap_or_default()
    }

    /// Where the packed setups are, all of them: what a fit frames. None without setups.
    pub fn bounds(&self) -> Option<BoundingBox> {
        self.layout.iter().map(|plate| plate.envelope).reduce(|a, b| a.union(&b))
    }

    /// The index in the last scene's `toolpaths` of `setup`'s toolpath.
    pub fn toolpath_index(&self, plate: &SetupId) -> Option<usize> {
        self.toolpath_plates.iter().position(|(id, _)| id == plate)
    }
}

/// The scene for `input`. Each layer whose inputs are unchanged is the same `Arc` as last time,
/// and so is the scene when every layer is.
pub fn build_scene(input: &SceneInput<'_>, memo: &mut SceneMemo) -> Arc<Scene> {
    let outline = input.outline;
    if !memo.outline.as_ref().is_some_and(|o| Arc::ptr_eq(o, outline)) {
        memo.outline = Some(Arc::clone(outline));
    }
    let outline_id = arc_id(outline);

    refresh_paths(input, memo);
    refresh_layout(outline, memo);
    let layout = memo.layout_revision;

    // The grid's axes cross at the selected setup's work origin, else the first setup's.
    let origin_plate =
        input.selected.and_then(|id| outline.setups.iter().position(|p| p.id == *id)).or(Some(0));
    let visibility = input.sources.visibility();

    let flags = ScenePicks::flags(outline, input.sources);
    let picks = match &memo.picks {
        Some((key, picks)) if key.outline == outline_id && key.flags == flags => Arc::clone(picks),
        _ => {
            let picks = Arc::new(ScenePicks::of(outline, &flags));
            memo.picks = Some((PicksKey { outline: outline_id, flags }, Arc::clone(&picks)));
            picks
        }
    };

    memo.mesh_ids_scratch.clear();
    memo.solids_shown_scratch.clear();
    memo.paths_shown_scratch.clear();
    memo.ops_shown_scratch.clear();
    for plate in &outline.setups {
        // Each node that draws, shown or not, and its mesh once decoded.
        for node in drawn(plate) {
            memo.solids_shown_scratch.push(shown(plate, &node, input.sources));
            memo.mesh_ids_scratch.push(mesh_id(input.sources, &node.mesh.source));
        }
        memo.paths_shown_scratch.push(!paths_hidden(plate, input.sources));
        for op in &plate.operations {
            let shown = input.sources.hides_nothing()
                || !input
                    .sources
                    .hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: op.id.clone() });
            memo.ops_shown_scratch.push(shown);
        }
    }
    std::mem::swap(&mut memo.mesh_ids, &mut memo.mesh_ids_scratch);
    std::mem::swap(&mut memo.solids_shown, &mut memo.solids_shown_scratch);
    std::mem::swap(&mut memo.paths_shown, &mut memo.paths_shown_scratch);
    std::mem::swap(&mut memo.ops_shown, &mut memo.ops_shown_scratch);
    let solids = match &memo.solids {
        Some((key, solids))
            if key.outline == outline_id
                && key.layout == layout
                && key.meshes == memo.mesh_ids
                && key.shown == memo.solids_shown
                && key.visibility == visibility
                && key.materials.as_ref().map(Arc::as_ptr) == input.sources.materials().map(Arc::as_ptr) =>
        {
            Arc::clone(solids)
        }
        _ => {
            let solids = Arc::new(build_solids(outline, &memo.layout, input.sources, &picks));
            let key = SolidsKey {
                outline: outline_id,
                layout,
                meshes: memo.mesh_ids.clone(),
                shown: memo.solids_shown.clone(),
                visibility,
                materials: input.sources.materials().cloned(),
            };
            memo.solids = Some((key, Arc::clone(&solids)));
            solids
        }
    };
    // The grid under every model, else under the beds.
    let grid_key = (arc_id(&solids), layout, origin_plate, visibility.grid);
    let grid = match &memo.grid {
        Some((key, grid)) if *key == grid_key => Arc::clone(grid),
        _ => {
            let origin = grid_origin(&memo.layout, origin_plate);
            let grid = grid_around(&solids, origin, visibility.grid)
                .unwrap_or_else(|| grid_of(&memo.layout, origin_plate, visibility.grid));
            let grid = Arc::new(grid);
            memo.grid = Some((grid_key, Arc::clone(&grid)));
            grid
        }
    };

    let toolpaths = match &memo.toolpaths {
        Some((key, paths))
            if key.outline == outline_id
                && key.layout == layout
                && key.paths == memo.path_ids
                && key.shown == memo.paths_shown
                && key.active.as_ref() == input.active
                && key.visibility == visibility.toolpaths
                && key.trim == input.trim_travel
                && key.ops_shown == memo.ops_shown
                && key.toolpath == input.toolpath =>
        {
            Arc::clone(paths)
        }
        _ => {
            let (paths, plates) = build_toolpaths(
                outline,
                &memo.layout,
                &memo.paths,
                input.sources,
                &input.toolpath,
                input.trim_travel,
                &picks,
            );
            memo.toolpath_plates = plates;
            let paths = Arc::new(paths);
            let key = PathsKey {
                toolpath: input.toolpath.clone(),
                outline: outline_id,
                layout,
                paths: memo.path_ids.clone(),
                shown: memo.paths_shown.clone(),
                active: input.active.cloned(),
                visibility: visibility.toolpaths,
                trim: input.trim_travel,
                ops_shown: memo.ops_shown.clone(),
            };
            memo.toolpaths = Some((key, Arc::clone(&paths)));
            paths
        }
    };

    let overlays = match &memo.overlays {
        Some((key, lines))
            if key.outline == outline_id
                && key.layout == layout
                && key.paths == memo.path_ids
                && key.shown == memo.paths_shown
                && key.ops_shown == memo.ops_shown
                && key.selected.as_ref() == input.selected =>
        {
            Arc::clone(lines)
        }
        _ => {
            let overlay = OverlayInput {
                outline,
                layout: &memo.layout,
                paths: &memo.paths,
                sources: input.sources,
                picks: &picks,
            };
            let lines = Arc::new(build_overlays(&overlay));
            let key = OverlaysKey {
                outline: outline_id,
                layout,
                paths: memo.path_ids.clone(),
                shown: memo.paths_shown.clone(),
                ops_shown: memo.ops_shown.clone(),
                selected: input.selected.cloned(),
            };
            memo.overlays = Some((key, Arc::clone(&lines)));
            lines
        }
    };

    let overlay = OverlayInput {
        outline,
        layout: &memo.layout,
        paths: &memo.paths,
        sources: input.sources,
        picks: &picks,
    };
    let plates = &memo.toolpath_plates;
    let toolpath = |plate: &SetupId| plates.iter().position(|(id, _)| id == plate);
    let placed = |plate: &SetupId| {
        plates.iter().enumerate().find(|(_, (id, _))| id == plate).map(|(index, (_, first))| (index, *first))
    };
    let (path_ids, paths_shown, ops_shown) = (&memo.path_ids, &memo.paths_shown, &memo.ops_shown);
    let marks = memoised(
        &mut memo.marks,
        |k| {
            k.outline == outline_id
                && k.layout == layout
                && k.paths == *path_ids
                && k.shown == *paths_shown
                && k.ops_shown == *ops_shown
                && k.active.as_ref() == input.active
        },
        || MarksKey {
            outline: outline_id,
            layout,
            paths: path_ids.clone(),
            shown: paths_shown.clone(),
            ops_shown: ops_shown.clone(),
            active: input.active.cloned(),
        },
        || {
            let mut marks = Vec::new();
            probe::marks(&overlay, input.active, toolpath, &mut marks);
            setup_markers::marks(&overlay, &mut marks);
            marks
        },
    );
    let ranges = memoised(
        &mut memo.ranges,
        |k| {
            k.outline == outline_id
                && k.paths == *path_ids
                && k.shown == *paths_shown
                && k.selection == input.selection
                && k.placed == *plates
        },
        || RangesKey {
            outline: outline_id,
            paths: path_ids.clone(),
            shown: paths_shown.clone(),
            selection: input.selection.to_vec(),
            placed: plates.clone(),
        },
        || {
            let mut ranges = Vec::new();
            overlays::ranges(&overlay, input.selection, placed, &mut ranges);
            ranges
        },
    );
    let toolpaths = match &memo.dimmed {
        Some(((base, held), paths)) if Arc::ptr_eq(base, &toolpaths) && Arc::ptr_eq(held, &ranges) => {
            Arc::clone(paths)
        }
        _ => {
            let paths = dimmed(&toolpaths, &ranges);
            memo.dimmed = Some(((toolpaths, Arc::clone(&ranges)), Arc::clone(&paths)));
            paths
        }
    };
    let ghost_kinds = &mut memo.ghost_kinds;
    let ghosts = memoised(
        &mut memo.ghosts,
        |k| k.outline == outline_id && k.layout == layout && k.paths == *path_ids && k.shown == *paths_shown,
        || OverlaysKey {
            outline: outline_id,
            layout,
            paths: path_ids.clone(),
            shown: paths_shown.clone(),
            ops_shown: Vec::new(),
            selected: None,
        },
        || {
            let mut ghosts = Vec::new();
            overlays::ghosts(&overlay, ghost_kinds, &mut ghosts);
            ghosts
        },
    );
    let suppressed = memoised(
        &mut memo.suppressed,
        |k| {
            k.outline == outline_id
                && k.layout == layout
                && k.paths == *path_ids
                && k.ops_shown == *ops_shown
                && k.selection == input.selection
                && k.toolpaths == visibility.toolpaths
        },
        || SuppressedKey {
            outline: outline_id,
            layout,
            paths: path_ids.clone(),
            ops_shown: ops_shown.clone(),
            selection: input.selection.to_vec(),
            toolpaths: visibility.toolpaths,
        },
        || {
            let mut paths = Vec::new();
            overlays::selected_suppressed(&overlay, input.selection, ghost_kinds, &mut paths);
            paths
        },
    );
    let labels = memoised(
        &mut memo.labels,
        |k| *k == (outline_id, layout),
        || (outline_id, layout),
        || {
            let mut labels = Vec::new();
            overlays::labels(&overlay, &mut labels);
            labels
        },
    );
    tool_model::refresh(&mut memo.tools, outline, &memo.paths, input.sources, input.flow_tool);
    let tools = memo.tools.layer.clone().unwrap_or_default();
    // The interactive flow (I3) will show the real tool in Prepare while it runs: leave these
    // out then.
    let on = input.standing_tools && !input.selection.is_empty();
    let tools_id = arc_id(&tools);
    let standing = memoised(
        &mut memo.standing,
        |k| {
            k.on == on
                && (!on
                    || (k.outline == outline_id
                        && k.layout == layout
                        && k.paths == memo.path_ids
                        && k.shown == memo.paths_shown
                        && k.ops_shown == memo.ops_shown
                        && k.selection == input.selection
                        && k.tools == tools_id
                        && k.toolpaths == visibility.toolpaths))
        },
        || StandingKey {
            on,
            outline: outline_id,
            layout,
            paths: memo.path_ids.clone(),
            shown: memo.paths_shown.clone(),
            ops_shown: memo.ops_shown.clone(),
            selection: input.selection.to_vec(),
            tools: tools_id,
            toolpaths: visibility.toolpaths,
        },
        || match on {
            true => standing::build(&standing::StandingInput {
                outline,
                layout: &memo.layout,
                paths: &memo.paths,
                sources: input.sources,
                tools: &memo.tools,
                selection: input.selection,
            }),
            false => Vec::new(),
        },
    );
    let layers = (memo.layout.as_slice(), layout);
    let marks = coordinate::layers(&input.coordinates, outline, layers, &mut memo.coordinate, marks);
    let overlays =
        origins::layers(input.selection, outline, &memo.layout, input.sources, &mut memo.origins, overlays);
    let picked = picking::Layers { layout: &memo.layout, layout_revision: layout, paths: &memo.paths };
    let (overlays, marks) = picking::layers(input, picked, &mut memo.picking, overlays, marks);

    if let Some(scene) = &memo.scene
        && Arc::ptr_eq(&scene.grid, &grid)
        && Arc::ptr_eq(&scene.solids, &solids)
        && Arc::ptr_eq(&scene.toolpaths, &toolpaths)
        && Arc::ptr_eq(&scene.overlays, &overlays)
        && Arc::ptr_eq(&scene.marks, &marks)
        && Arc::ptr_eq(&scene.ranges, &ranges)
        && Arc::ptr_eq(&scene.ghosts, &ghosts)
        && Arc::ptr_eq(&scene.suppressed, &suppressed)
        && Arc::ptr_eq(&scene.labels, &labels)
        && Arc::ptr_eq(&scene.tools, &tools)
        && Arc::ptr_eq(&scene.standing, &standing)
    {
        return Arc::clone(scene);
    }
    let scene = Arc::new(Scene {
        grid,
        solids,
        toolpaths,
        overlays,
        marks,
        ranges,
        ghosts,
        suppressed,
        labels,
        tools,
        standing,
    });
    memo.scene = Some(Arc::clone(&scene));
    scene
}

/// What the overlay layer is built from.
#[derive(Clone, Copy)]
struct OverlayInput<'a> {
    pub(super) outline: &'a Outline,
    pub(super) layout: &'a [SetupLayout],
    pub(super) paths: &'a HashMap<SetupId, PathCache>,
    pub(super) sources: &'a dyn SceneSources,
    pub(super) picks: &'a ScenePicks,
}

/// The overlay segments: what every scene has, then what each overlay file adds.
fn build_overlays(input: &OverlayInput<'_>) -> Vec<Segment> {
    let mut lines = Vec::new();
    base::push(input, &mut lines);
    markers::push(input, &mut lines);
    probe::push(input, &mut lines);
    lines
}
