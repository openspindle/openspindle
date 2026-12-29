//! What changes from frame to frame without changing the scene: the theme's colours, the view
//! options, playback and what the pointer is over. The viewer turns these into uniforms; none
//! of them rebuilds or re-uploads anything.

use glam::Vec3;

use crate::scene::{LineStyle, PickId};
use openspindle_mesh::Rgba;

/// The colours the scene is drawn in, resolved from the theme (sRGB). The theme owns them:
/// there is no default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// What the viewport is cleared to: `background` at its foot, fading into `background_top`
    /// at its top.
    pub background: Rgba,
    pub background_top: Rgba,
    /// The grid's minor lines, and its major ones (every fifth); the alpha is how much of them
    /// shows.
    pub grid: Rgba,
    pub grid_major: Rgba,
    /// The grid's X and Y axes, through its origin.
    pub grid_axis_x: Rgba,
    pub grid_axis_y: Rgba,
    /// What cuts: a tool model's flutes.
    pub cut: Rgba,
    pub rapid: Rgba,
    /// The probe's moves.
    pub probe_path: Rgba,
    /// Where the tool goes next, during playback (drawn faint over everything).
    pub path_ahead: Rgba,
    /// What highlighted solids are tinted towards.
    pub highlight: Rgba,
    /// The solids' edges in the edges style (its alpha is how much of them shows).
    pub edge: Rgba,
    pub axis_x: Rgba,
    pub axis_y: Rgba,
    pub axis_z: Rgba,
    pub bounds: Rgba,
    pub outline: Rgba,
    pub selection: Rgba,
    /// What a click would select.
    pub hover: Rgba,
    pub sample: Rgba,
    pub contact: Rgba,
    /// The glow where the probe touches next (`Touch`).
    pub glow: Rgba,
    pub suppressed: Rgba,
    pub error: Rgba,
    pub warning: Rgba,
    /// The border of a point mark that is not selected (its fill is white).
    pub point_border: Rgba,
    /// A tool model's shaft (its flutes are in `cut`).
    pub tool_shaft: Rgba,
    /// Cutting moves: feeds and arcs.
    pub feed: Rgba,
    /// Moves down into the material and up out of it, and feeds between cuts.
    pub plunge: Rgba,
    pub retract: Rgba,
    pub link: Rgba,
    /// The cones where an operation's moves begin and end.
    pub path_entry: Rgba,
    pub path_exit: Rgba,
}

impl Palette {
    /// The colour a line or mark of `style` is drawn in: its role's, or its own.
    pub fn colour(&self, style: LineStyle) -> Rgba {
        match style {
            LineStyle::AxisX => self.axis_x,
            LineStyle::AxisY => self.axis_y,
            LineStyle::AxisZ => self.axis_z,
            LineStyle::Bounds => self.bounds,
            LineStyle::Outline => self.outline,
            LineStyle::Selection => self.selection,
            LineStyle::Hover => self.hover,
            LineStyle::Sample => self.sample,
            LineStyle::Contact => self.contact,
            LineStyle::Suppressed => self.suppressed,
            LineStyle::Error => self.error,
            LineStyle::Warning => self.warning,
            LineStyle::PointBorder => self.point_border,
            LineStyle::Custom(c) => c,
        }
    }
}

/// How solids are drawn.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VisualStyle {
    /// Smoothly shaded.
    Smooth,
    /// Shaded, with the edges where faces crease and the outline drawn over them, as CAD and
    /// CAM programs draw a model.
    #[default]
    Edges,
}

/// The per-frame look: colours, view options and lighting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub palette: Palette,
    pub show_rapids: bool,
    pub style: VisualStyle,
    pub rig: LightRig,
    /// The colour the key lights that are on are outlined in, where they are: while their
    /// settings are open; None draws none.
    pub light_outlines: Option<Rgba>,
}

impl Look {
    /// `palette` (the theme's), rapids hidden, shaded with edges, the default lighting, no light
    /// outlines.
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            show_rapids: false,
            style: VisualStyle::default(),
            rig: LightRig::default(),
            light_outlines: None,
        }
    }
}

/// How the viewer lights solids (solids.wgsl): up to three rectangular key lights (softboxes) at
/// positions that turn with the view, a fill, the sky and the ground, tone mapping, and offsets to metal
/// finishes. Display only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightRig {
    /// Up to three key lights; key 1 is the main one.
    pub keys: [KeyLight; 3],
    pub fill_intensity: f32,
    /// The share of the fill's specular, 0–1.
    pub fill_specular: f32,
    pub sky: f32,
    pub ground: f32,
    /// How strongly shiny and metal surfaces reflect the sky and the ground.
    pub environment: f32,
    pub tone_mapping: bool,
    pub exposure: f32,
    /// Added to metal finishes' (metallic ≥ 0.5) roughness and metallic, clamped 0–1.
    pub metal_roughness: f32,
    pub metal_metallic: f32,
}

impl Default for LightRig {
    fn default() -> Self {
        Self {
            keys: [
                KeyLight {
                    on: true,
                    around: -35.0,
                    up: 50.0,
                    distance: 3.0,
                    width: 0.8,
                    height: 0.5,
                    intensity: 2.0,
                    temperature: 5600.0,
                },
                // A smaller key from the right-rear.
                KeyLight {
                    on: false,
                    around: 120.0,
                    up: 35.0,
                    distance: 3.0,
                    width: 0.4,
                    height: 0.25,
                    intensity: 1.2,
                    temperature: 6500.0,
                },
                // A rim from above-behind.
                KeyLight {
                    on: false,
                    around: 180.0,
                    up: 65.0,
                    distance: 3.0,
                    width: 0.35,
                    height: 0.2,
                    intensity: 1.0,
                    temperature: 7000.0,
                },
            ],
            fill_intensity: 0.85,
            fill_specular: 0.1,
            sky: 0.85,
            ground: 0.32,
            environment: 0.45,
            tone_mapping: true,
            exposure: 1.1,
            metal_roughness: 0.1,
            metal_metallic: 0.0,
        }
    }
}

/// One key light: a one-sided rectangular area light (a softbox) at a position that turns with
/// the view, facing the scene's centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyLight {
    pub on: bool,
    /// Its centre: degrees round from straight behind the viewer (negative to their left, ±180
    /// behind the scene), degrees up, and its distance from the scene's centre, in scene radii.
    pub around: f32,
    pub up: f32,
    pub distance: f32,
    /// Its size in scene radii. The width lies horizontal to the view, at right angles to the
    /// view's up and to the direction towards the scene's centre; the height is at right angles
    /// to the width, upright as the view is. The larger it is, the softer its highlights.
    pub width: f32,
    pub height: f32,
    pub intensity: f32,
    /// Kelvin.
    pub temperature: f32,
}

/// The move under way and how far along it the tool is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CurrentMove {
    pub index: u32,
    /// 0–1.
    pub fraction: f32,
}

/// Where one toolpath's playback is (the job frame): moves `[skipped, revealed)` drawn made, the
/// rest faint, the move under way drawn made up to the tool, and the path ahead `[current,
/// ahead_end)` drawn faint over everything.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Playback {
    /// Which of the scene's toolpaths it plays (an index into `Scene::toolpaths`).
    pub toolpath: usize,
    /// The moves before the line the job starts from, which it does not make.
    pub skipped: u32,
    pub revealed: u32,
    pub current: Option<CurrentMove>,
    /// The end of the path ahead; at or before the current move, there is none.
    pub ahead_end: u32,
}

/// The tool shown during playback: `count` of `Scene::tools` from `first`, with its tip at `tip`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiveTool {
    pub first: u32,
    pub count: u32,
    /// In the scene.
    pub tip: Vec3,
}

/// Where the probe touches next: a glowing dot lying on the surface it meets.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Touch {
    /// In the scene.
    pub at: Vec3,
    /// The surface's, facing back along the probe's move.
    pub normal: Vec3,
}

/// The per-frame overlay state. New kinds of overlay become new `Default` fields here.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiveOverlay {
    pub playback: Option<Playback>,
    /// What the pointer is over.
    pub hover: Option<PickId>,
    /// What is selected.
    pub highlight: Option<PickId>,
    /// The tool, during playback.
    pub tool: Option<LiveTool>,
    /// Where the probe touches next, during playback.
    pub touch: Option<Touch>,
}
