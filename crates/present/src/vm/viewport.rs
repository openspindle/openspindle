//! The 3D views' view models: the scene, the camera, the view options and the pick table.

use std::sync::Arc;

use openspindle_app::{Command, FitBox, PickHit, ViewCmd, ViewportId};
use openspindle_mesh::MeshData;
use openspindle_scene::{
    Insets, LightRig, LiveOverlay, Look, OrbitCamera, PITCH, Palette, Scene, Vec3, VisualStyle,
};

use super::{ActionVm, MenuEntryVm, VisibilityVm};
use crate::icon::IconId;
use crate::scene_build::ScenePick;

/// A 3D viewer: its scene, camera and per-frame overlay.
#[derive(Clone, Debug)]
pub struct ViewportVm {
    pub id: ViewportId,
    pub scene: Arc<Scene>,
    pub camera: OrbitCamera,
    /// How it looks, but for the theme's colours: see [`LookVm::look`].
    pub look: LookVm,
    pub live: LiveOverlay,
    pub toolbar: ViewerToolbarVm,
    /// The view cube's house: "Home View", the default direction, refitted.
    pub home: ActionVm,
    /// Looking straight down or up, the view cube's quarter turns about Z.
    pub turns: Option<TurnsVm>,
    /// What a pick id points at (the scene's solids, toolpaths and overlays).
    pub picks: Arc<PickTable>,
    /// The box to frame now: set until the viewer has framed its scene once (see
    /// [`ViewportVm::fit`]).
    pub pending_fit: Option<FitBox>,
    /// What a click selects, what for, and what is selected.
    pub selection: super::SelectionVm,
    /// The Visibility panel the eye in its corner opens.
    pub visibility: VisibilityVm,
}

/// How straight on a face of the view cube the camera looks to count as looking at it (the
/// cosine).
pub const STRAIGHT: f32 = 0.9999;

/// The view cube's turns while it is looked at straight down or up (`RotateCcw`, `RotateCw`):
/// "Rotate 90° Counterclockwise" and "Rotate 90° Clockwise", on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnsVm {
    pub counterclockwise: ActionVm,
    pub clockwise: ActionVm,
}

impl ViewportVm {
    /// The view seen from `camera`.
    pub fn camera_command(&self, camera: OrbitCamera) -> Command {
        Command::View(ViewCmd::Camera { viewport: self.id, camera })
    }

    /// That the view is `size` points large now.
    pub fn resized(&self, size: [f32; 2]) -> Command {
        Command::View(ViewCmd::Resized { viewport: self.id, size })
    }

    /// What the pointer is over in the view now.
    pub fn hover(&self, target: Option<PickHit>) -> Command {
        Command::View(ViewCmd::Hover { viewport: self.id, target })
    }

    /// The view turned by a drag of `dx`, `dy` points, a turn across `span` points.
    pub fn orbited(&self, dx: f32, dy: f32, span: f32) -> Command {
        let mut turned = self.camera;
        turned.orbit(dx, dy, span);
        self.camera_command(turned)
    }

    /// The view from `dir` (a face's, an edge's or a corner's of the view cube, in whole half
    /// sides from its middle: a face straight on, an edge at 45°, a corner isometric), keeping
    /// the target and the zoom. Straight down or up it keeps its heading, to the quarter turn.
    pub fn looking_from(&self, dir: [i8; 3]) -> Command {
        let camera = self.camera;
        let back = Vec3::new(f32::from(dir[0]), f32::from(dir[1]), f32::from(dir[2])).normalize();
        let mut looking = camera;
        looking.pitch = back.z.asin().to_degrees().clamp(*PITCH.start(), *PITCH.end());
        looking.yaw = match dir[0] == 0 && dir[1] == 0 {
            true => quarter_turns(camera.yaw, 0.0),
            false => back.x.atan2(-back.y).to_degrees().rem_euclid(360.0),
        };
        self.camera_command(looking)
    }

    /// The pending fit, framing its box in what `covered` (the panels and cards over the view)
    /// leaves free. None without a box to fit.
    pub fn fit(&self, covered: Insets) -> Option<Command> {
        let bounds = self.pending_fit?;
        Some(Command::View(ViewCmd::Fit { viewport: self.id, bounds: Some(bounds), covered }))
    }

    /// Whether the tool on show (`LiveOverlay::tool`) is in front of `at`, so that the work
    /// origin's axis letters hide behind it as their lines do.
    pub fn behind_tool(&self, at: Vec3) -> bool {
        let Some(tool) = self.live.tool else { return false };
        // From `at` to the eye; orthographic, to the eye's plane.
        let to_eye = match self.camera.perspective() {
            true => self.camera.eye() - at,
            false => self.camera.back() * self.camera.depth(at),
        };
        let mut parts = self.scene.tools.iter().skip(tool.first as usize).take(tool.count as usize);
        parts.any(|part| crosses(&part.mesh, at - tool.tip, to_eye))
    }
}

/// `yaw` rounded to the quarter turn, then turned by `quarters` quarter turns, degrees.
pub(crate) fn quarter_turns(yaw: f32, quarters: f32) -> f32 {
    ((yaw / 90.0).round() * 90.0 + 90.0 * quarters).rem_euclid(360.0)
}

/// Whether the segment from `from` to `from + along` (in the mesh's frame) passes through one of
/// `mesh`'s triangles, but at its very start.
fn crosses(mesh: &MeshData, from: Vec3, along: Vec3) -> bool {
    let corner = |i: u32| mesh.positions.get(i as usize).map(|p| Vec3::from_array(*p));
    mesh.indices.as_chunks::<3>().0.iter().any(|&[i, j, k]| match (corner(i), corner(j), corner(k)) {
        (Some(a), Some(b), Some(c)) => through_triangle(from, along, [a, b, c]),
        _ => false,
    })
}

/// Möller and Trumbore's test of the segment against the triangle `[a, b, c]`.
fn through_triangle(from: Vec3, along: Vec3, [a, b, c]: [Vec3; 3]) -> bool {
    let (ab, ac) = (b - a, c - a);
    let p = along.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = det.recip();
    let s = from - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(ab);
    let v = along.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = ac.dot(q) * inv;
    t > 1e-4 && t < 1.0
}

/// The view options of a viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookVm {
    pub show_rapids: bool,
    pub style: VisualStyle,
}

impl LookVm {
    /// The full look with the theme's palette.
    pub fn look(&self, palette: Palette) -> Look {
        Look {
            palette,
            show_rapids: self.show_rapids,
            style: self.style,
            rig: LightRig::default(),
            light_outlines: None,
        }
    }
}

/// What the scene's pick ids point at, and what clicking each emits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickTable {
    pub entries: Vec<PickEntryVm>,
    /// What a click on nothing emits (a model's view selects nothing); empty for nothing.
    pub miss: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickEntryVm {
    pub pick: openspindle_scene::PickId,
    /// What it is of a setup; None for a part of a model on its own (a fixture's document).
    pub target: Option<ScenePick>,
    /// What a click on it whole emits, in order (selects its setup, or its model).
    pub click: Vec<Command>,
    /// Its body, whose faces, edges and vertices a click selects and whose points a purpose
    /// takes; None for what has none (a toolpath, a flag).
    pub body: Option<super::BodyVm>,
}

impl PickTable {
    pub fn get(&self, pick: openspindle_scene::PickId) -> Option<&PickEntryVm> {
        self.entries.iter().find(|entry| entry.pick == pick)
    }
}

/// The viewer's toolbar.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewerToolbarVm {
    pub zoom_in: ActionVm,
    pub zoom_out: ActionVm,
    /// "Zoom to Fit".
    pub fit: ActionVm,
    /// The Visual Style button's icon: the chosen style's (Shaded a cylinder, Shaded with Visible
    /// Edges Only a cuboid).
    pub style_icon: IconId,
    /// "Visual Style": the button's name.
    pub style_title: &'static str,
    /// Its menu: the visual styles, "Show Rapids" in a view that draws a toolpath, and the
    /// "Camera" projections (Fusion's View > Camera), each marked while chosen or on.
    pub style_menu: Vec<MenuEntryVm>,
    /// "Selection Filters": its menu's name.
    pub selection_title: &'static str,
    /// Its menu in a document's view: every kind a click there may select, each checked while it may.
    pub selection_filters: Option<Vec<MenuEntryVm>>,
    /// The lighting debug panel's button shows (Settings > Privacy's log level is Debug or Trace).
    pub debug: bool,
}

/// The view cube as assistive technology names it: by the view a click would go to (a unit
/// direction, X right, Y back, Z up: "Top front view"), else "View Cube".
pub fn cube_name(view: Option<[i8; 3]>) -> String {
    let Some(dir) = view else { return "View Cube".to_owned() };
    let words = [(dir[2], "top", "bottom"), (dir[1], "back", "front"), (dir[0], "right", "left")];
    let mut name = words
        .into_iter()
        .filter_map(|(along, plus, minus)| match along {
            0 => None,
            1 => Some(plus),
            _ => Some(minus),
        })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(first) = name.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    name + " view"
}

/// The fit a viewport's toolbar emits.
pub(crate) fn fit(viewport: ViewportId, bounds: Option<FitBox>) -> Command {
    Command::View(ViewCmd::Fit { viewport, bounds, covered: Insets::default() })
}
