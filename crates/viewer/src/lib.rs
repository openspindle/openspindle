//! OpenSpindle's 3D viewer. It draws a [`Scene`] with wgpu into a render pass someone else owns
//! (egui-wgpu's): `prepare` diffs the scene's layers, uploads what is new and writes the
//! per-frame uniforms; `paint` only records draws.
//!
//! Each layer of the scene is rebuilt only when its `Arc` is new; decoded meshes and toolpath
//! moves are uploaded once, shared between views and kept while a view's scene refers to them.
//! Everything per frame (the palette, the rapids mask, playback, hover) is a uniform.
//!
//! Asked to (`RenderInput::draw_ids`), a view that held still since its last frame also draws
//! its toolpaths' ids and reads them back, for [`ViewerGpu::moves_near`] (ids.rs).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod cones;
mod edges;
mod frame;
mod grid;
mod ids;
mod lights;
mod lines;
mod offscreen;
mod overlays;
mod paths;
mod pipelines;
mod record;
mod solids;
mod uniforms;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::PoisonError;

use openspindle_scene::{LiveOverlay, Look, Mat4, OrbitCamera, Scene};
use wgpu::util::DeviceExt;

use edges::EdgeBuffer;
use frame::{frame_uniform, id_key};
pub use ids::MovesNear;
use lights::light_outlines;
use lines::LineBuffer;
use overlays::OverlayPipelines;
use paths::MoveBuffer;
use pipelines::Pipelines;
use record::{LinePass, LineSource, Op};
use solids::{GpuMesh, MeshEntry};
use uniforms::DRAW_BLOCK;
use view::{Shape, ViewGpu};

pub use offscreen::{Lens, OffscreenCamera, OffscreenError, OffscreenImage, OffscreenInput};

/// The render pass the viewer draws in: its formats and sample count. Pipelines are built for
/// them once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuTarget {
    pub color_format: wgpu::TextureFormat,
    pub depth_format: wgpu::TextureFormat,
    pub samples: u32,
}

/// A device and its queue with the render pass the viewer draws in: what a viewer needs to draw
/// off the window.
#[derive(Debug, Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub target: GpuTarget,
}

/// One viewport's state on the GPU (its layers, uniforms and sorted draws). The UI picks the
/// keys; meshes and moves are shared between views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewKey(pub u64);

/// The viewport this frame: its size in physical pixels, and how many pixels a point is (line
/// widths are in points).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub viewport_px: [u32; 2],
    pub pixels_per_point: f32,
}

/// What one frame of one view draws.
#[derive(Debug, Clone, Copy)]
pub struct RenderInput<'a> {
    pub scene: &'a Scene,
    pub camera: &'a OrbitCamera,
    pub look: &'a Look,
    pub live: &'a LiveOverlay,
    pub target: Target,
    /// Whether to draw the toolpaths' ids too, for picking ([`ViewerGpu::moves_near`]). They
    /// are drawn once the view holds still: in a frame that shows what the last one did.
    pub draw_ids: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    #[error("the viewer's GPU pipelines could not be built: {0}")]
    Pipeline(String),
}

/// The share of a made move's opacity a move still to come is drawn with.
const COMING_OPACITY: f32 = 0.3;
/// Rapids' opacity.
const RAPID_OPACITY: f32 = 0.85;
/// The path ahead's opacity and width in points.
const AHEAD: (f32, f32) = (0.3, 1.5);
/// Toolpaths' width in points, never under a pixel (one on a Retina display): selected ones too,
/// which show only by their opacity.
const PATH_WIDTH: f32 = 0.5;
/// The edges style's width: millimetres on the solids, kept within these points.
const EDGE_WIDTH: (f32, f32, f32) = (0.22, 0.375, 0.75);
/// How far the edges are drawn towards the eye, millimetres, so that their faces don't hide
/// them.
const EDGE_LIFT: f32 = 0.15;
/// How far hovered solids are tinted towards the highlight colour.
const HOVER_TINT: f32 = 0.15;
/// While a solid is selected, how far the others are drawn towards the view's background, and
/// the share of their opacity the see-through ones keep (the stock's veil over what is selected
/// stays faint; opaque ones stay opaque, so that their insides don't show).
const DIMMED: (f32, f32) = (0.5, 0.35);
/// The lights' colours and the fill's direction (solids.wgsl); their intensities, the key's place
/// and size, the reflection's strength and the tone mapping are the look's `LightRig`. The sky
/// and the ground; a cool fill from the viewer's right, which turns with the view (towards the
/// light, along the view's right, up and back).
const SKY: u32 = 0xf2f6ff;
const GROUND: u32 = 0xd9d2c8;
const FILL: ([f32; 3], u32) = ([0.8, -0.15, 0.6], 0xdce8ff);
/// Metal finishes, which the rig's metal offsets change: at least this metallic.
const METAL: f32 = 0.5;

/// GL's clip depth (−1…1) to wgpu's (0…1).
const GL_TO_WGPU: Mat4 = Mat4::from_cols_array(&[
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 0.5, 0.0, //
    0.0, 0.0, 0.5, 1.0,
]);

/// The viewer on the GPU: pipelines, the shared mesh and move caches, and a state per view. It
/// lives in egui-wgpu's callback resources.
pub struct ViewerGpu {
    target: GpuTarget,
    pipelines: Pipelines,
    overlays: OverlayPipelines,
    cones: cones::ConeGpu,
    /// The segment quad's corners: piece 0, then piece 1 (a move's two pieces in the live pass).
    corners: wgpu::Buffer,
    cube: GpuMesh,
    cube_edges: EdgeBuffer,
    /// Draw slots are this far apart in a view's draw buffer (the device's uniform alignment).
    stride: u64,
    meshes: HashMap<usize, MeshEntry>,
    moves: HashMap<usize, MoveBuffer>,
    views: HashMap<ViewKey, ViewGpu>,
    offscreen: offscreen::Offscreen,
    /// How decals' pictures are read: smoothly, clamped at their edges.
    decal_sampler: wgpu::Sampler,
}

impl ViewerGpu {
    /// Builds the pipelines for `target`.
    pub fn new(device: &wgpu::Device, target: GpuTarget) -> Result<Self, ViewerError> {
        let pipelines = Pipelines::new(device, target)?;
        let overlays = OverlayPipelines::new(device, target, &pipelines)?;
        let cones = cones::ConeGpu::new(device, target, &pipelines)?;
        let quad = [(0.0, -0.5), (1.0, -0.5), (1.0, 0.5), (0.0, -0.5), (1.0, 0.5), (0.0, 0.5)];
        let corners: Vec<[f32; 3]> =
            [0.0f32, 1.0].iter().flat_map(|&piece| quad.map(|(x, y)| [x, y, piece])).collect();
        let corners = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer corners"),
            contents: bytemuck::cast_slice(&corners),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
        Ok(Self {
            target,
            pipelines,
            overlays,
            cones,
            corners,
            cube: GpuMesh::cube(device),
            cube_edges: EdgeBuffer::cube(device),
            stride: DRAW_BLOCK.div_ceil(align) * align,
            meshes: HashMap::new(),
            moves: HashMap::new(),
            views: HashMap::new(),
            offscreen: offscreen::Offscreen::default(),
            decal_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("viewer decal pictures"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        })
    }

    /// The formats and samples the pipelines are built for.
    pub fn target(&self) -> GpuTarget {
        self.target
    }

    /// Before the render pass: rebuilds the layers of `input.scene` whose `Arc` is new, uploads
    /// what they need, writes `view`'s uniforms and sorts its draws.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: ViewKey,
        input: &RenderInput<'_>,
    ) {
        let state =
            self.views.entry(view).or_insert_with(|| ViewGpu::new(device, &self.pipelines, self.stride));
        let evict = state.update(device, input.scene, &mut self.meshes, &mut self.moves);
        if evict {
            self.evict();
        }
        // New meshes' decal pictures, which need the queue.
        for entry in self.meshes.values_mut() {
            entry.upload_decals(device, queue, &self.pipelines.decal_layout, &self.decal_sampler);
        }
        let Some(state) = self.views.get_mut(&view) else { return };
        let frame = frame_uniform(input);
        let key = id_key(input, &frame);
        let draw_ids = input.draw_ids && state.last_key == Some(key) && state.ids_key() != Some(key);
        state.last_key = Some(key);
        queue.write_buffer(&state.frame, 0, bytemuck::bytes_of(&frame));
        state.lights = match input.look.light_outlines {
            Some(colour) => LineBuffer::new(device, "viewer light outlines", &light_outlines(input, colour)),
            None => LineBuffer::empty(),
        };
        state.record(input, &self.moves, self.stride, draw_ids);
        state.reserve(device, &self.pipelines, self.stride, state.recorder.slots());
        if !state.recorder.bytes.is_empty() {
            queue.write_buffer(&state.draws, 0, &state.recorder.bytes);
        }
        if draw_ids {
            state.draw_ids(device, queue, &self.pipelines, &self.corners, &self.moves, key);
        }
    }

    /// The toolpath moves drawn within `radius` pixels of `at` (pixels from the view's top
    /// left) in `view` as `input` shows it, from the view's id image: `Pending` until an image
    /// of this very frame is back (ask for one with `RenderInput::draw_ids`).
    pub fn moves_near(
        &self,
        device: &wgpu::Device,
        view: ViewKey,
        input: &RenderInput<'_>,
        at: [f32; 2],
        radius: f32,
    ) -> MovesNear {
        let Some(state) = self.views.get(&view) else { return MovesNear::Pending };
        let key = id_key(input, &frame_uniform(input));
        let mut ids = state.ids.lock().unwrap_or_else(PoisonError::into_inner);
        match ids.as_mut() {
            Some(ids) => ids.near(device, &key, at, radius),
            None => MovesNear::Pending,
        }
    }

    /// Records `view`'s draws, as `prepare` left them, into `pass` (its viewport and scissor
    /// already set to the view).
    pub fn paint(&self, view: ViewKey, pass: &mut wgpu::RenderPass<'static>) {
        let Some(state) = self.views.get(&view) else { return };
        let p = &self.pipelines;
        pass.set_bind_group(0, &state.frame_group, &[]);
        for op in &state.recorder.ops {
            match op {
                Op::Background { slot } => {
                    pass.set_pipeline(&p.background);
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.draw(0..3, 0..1);
                }
                Op::Grid { slot } => {
                    pass.set_pipeline(&p.grid);
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.draw(0..3, 0..1);
                }
                Op::Solid { shape, transparent, slot } => {
                    let (mesh, decals) = match shape {
                        Shape::Mesh(key) => match self.meshes.get(key) {
                            Some(entry) => (&entry.mesh, entry.decals.as_slice()),
                            None => continue,
                        },
                        Shape::Box => (&self.cube, &[][..]),
                    };
                    pass.set_pipeline(if *transparent { &p.solids_transparent } else { &p.solids_opaque });
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                    // Its decals over it, with its placement and opacity.
                    for decal in decals {
                        let Some(group) = &decal.group else { continue };
                        pass.set_pipeline(&p.decals);
                        pass.set_bind_group(2, group, &[]);
                        pass.set_vertex_buffer(0, decal.vertices.slice(..));
                        pass.set_index_buffer(decal.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..decal.index_count, 0, 0..1);
                    }
                }
                Op::Lines { source, pass: how, slot } => {
                    let lines = match source {
                        LineSource::Overlays => &state.overlays,
                        LineSource::Axes => &state.axes,
                        LineSource::Lights => &state.lights,
                    };
                    let Some(buffer) = &lines.buffer else { continue };
                    pass.set_pipeline(match how {
                        LinePass::Over => &p.lines_over,
                        LinePass::Tested => &p.lines_tested,
                        LinePass::Depth => &p.lines_depth,
                    });
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.set_vertex_buffer(0, self.corners.slice(..));
                    pass.set_vertex_buffer(1, buffer.slice(..));
                    pass.draw(0..6, 0..lines.count);
                }
                Op::Edges { shape, slot } => {
                    let edges = match shape {
                        Shape::Mesh(key) => match self.meshes.get(key) {
                            Some(entry) => &entry.edges,
                            None => continue,
                        },
                        Shape::Box => &self.cube_edges,
                    };
                    let Some(buffer) = &edges.buffer else { continue };
                    pass.set_pipeline(&p.edges);
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.set_vertex_buffer(0, self.corners.slice(..));
                    pass.set_vertex_buffer(1, buffer.slice(..));
                    pass.draw(0..6, 0..edges.count);
                }
                Op::Overlay(op) => state.extras.paint(op, self, &state.draws_group, pass),
                Op::Cones { path, slot } => {
                    state.cones.paint(&self.cones, *path, *slot, &state.draws_group, pass)
                }
                Op::Path { key, chunk, count, slot, live } => {
                    let Some(chunk) = self.moves.get(key).and_then(|m| m.chunks.get(*chunk)) else {
                        continue;
                    };
                    pass.set_pipeline(&p.paths);
                    pass.set_bind_group(1, &state.draws_group, &[*slot]);
                    pass.set_vertex_buffer(0, self.corners.slice(..));
                    pass.set_vertex_buffer(1, chunk.buffer.slice(..));
                    pass.draw(0..6, 0..*count);
                    if let Some((slot, range)) = live {
                        pass.set_bind_group(1, &state.draws_group, &[*slot]);
                        pass.draw(0..12, range.clone());
                    }
                }
            }
        }
    }

    /// Drops `view`'s state (a viewport that went away).
    pub fn forget(&mut self, view: ViewKey) {
        if self.views.remove(&view).is_some() {
            self.evict();
        }
    }

    /// Drops the meshes and moves no view's layers refer to any more.
    fn evict(&mut self) {
        let meshes: HashSet<usize> = self
            .views
            .values()
            .flat_map(|v| {
                v.solids
                    .iter()
                    .filter_map(|s| match s.shape {
                        Shape::Mesh(key) => Some(key),
                        Shape::Box => None,
                    })
                    .chain(v.extras.mesh_keys())
            })
            .collect();
        let moves: HashSet<usize> = self
            .views
            .values()
            .flat_map(|v| v.paths.iter().map(|p| p.key).chain(v.extras.move_keys()))
            .collect();
        self.meshes.retain(|k, _| meshes.contains(k));
        self.moves.retain(|k, _| moves.contains(k));
    }
}
