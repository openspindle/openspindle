//! The viewer's own overlay drawing: what the overlay segments cannot show. The ghosts (moves a
//! setup leaves out, faint under the toolpaths), the selected suppressed operations (under them,
//! as toolpaths are drawn), the selected move ranges (more opaque, over them), the
//! tool model during playback, the marks (probe samples and touch-offs lying face up, points
//! facing the view) and the next touch's glow. Each scene layer is uploaded once, when its `Arc`
//! is new; playback only changes uniforms.

use std::collections::HashMap;
use std::future::Future;
use std::ops::Range;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytemuck::{Pod, Zeroable};
use openspindle_scene::{
    Mark, MarkShape, Mat4, PathRange, Scene, Shown, ToolPart, ToolSolid, Toolpath, Vec2, Vec3, VisualStyle,
};
use wgpu::util::DeviceExt;

use crate::cones;
use crate::frame::edge_bias;
use crate::lines;
use crate::paths::{self, MoveBuffer};
use crate::pipelines::Pipelines;
use crate::record::{Block, Op, Recorder, kind_colours, mat, path_width};
use crate::solids::{self, MeshEntry};
use crate::uniforms::{DRAW_BLOCK, EdgeDraw, PathDraw, SolidDraw};
use crate::view::{Shape, same};
use crate::{GpuTarget, RenderInput, ViewerError};

const COMMON: &str = include_str!("shaders/common.wgsl");
const SOURCE: &str = include_str!("shaders/overlays.wgsl");

/// Ghosts' opacity and width in points.
const GHOST: (f32, f32) = (0.45, 0.75);
/// The next touch's size on screen, points.
const GLOW_SIZE: f32 = 32.0;
/// A point's radius on screen, points.
const POINT_RADIUS: f32 = 3.0;
/// A tool model's finish: metallic and roughness of its flutes and of its shaft.
const FLUTES: (f32, f32) = (0.55, 0.35);
const SHAFT: (f32, f32) = (0.55, 0.3);
/// How far above its entry cone a standing tool's tip is, points.
const STAND_GAP: f32 = 2.0;
/// The most standing tools a frame draws (the first in the scene's order), so a select-all
/// cannot add hundreds of draws.
const MAX_STANDING: usize = 32;

/// Straight alpha over what is there, keeping the target's alpha (as the other overlays).
const BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// overlays.wgsl's `OverlayDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayDraw {
    play: [i32; 4],
    centre: [f32; 4],
    normal: [f32; 4],
    colour: [f32; 4],
}

const _: () = assert!(size_of::<OverlayDraw>() as u64 <= DRAW_BLOCK);

/// One mark, as overlays.wgsl's instance attributes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MarkInstance {
    centre: [f32; 3],
    radius: f32,
    /// Style, shape, shown, toolpath.
    info: [u32; 4],
    window: [u32; 2],
    opacity: f32,
    custom: [f32; 4],
}

const MARK: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32, 2 => Uint32x4, 3 => Uint32x2, 4 => Float32, 5 => Float32x4
];

/// The overlays' pipelines, built once with the others.
pub(crate) struct OverlayPipelines {
    marks: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
}

impl OverlayPipelines {
    /// Builds them inside a validation error scope; a failure is the scope's error.
    pub fn new(device: &wgpu::Device, target: GpuTarget, pipelines: &Pipelines) -> Result<Self, ViewerError> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = Self::build(device, target, pipelines);
        let mut popped = std::pin::pin!(scope.pop());
        match popped.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Some(error)) => Err(ViewerError::Pipeline(error.to_string())),
            _ => Ok(built),
        }
    }

    fn build(device: &wgpu::Device, target: GpuTarget, pipelines: &Pipelines) -> Self {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer overlays"),
            bind_group_layouts: &[Some(&pipelines.frame_layout), Some(&pipelines.draw_layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer overlays"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{SOURCE}").into()),
        });
        let encode = if target.color_format.is_srgb() { 0.0 } else { 1.0 };
        let constants = [("ENCODE_SRGB", encode)];
        let marks_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<MarkInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &MARK,
        })];
        let pipeline = |label: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            let options = wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: options.clone(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                // Over everything, writing no depth.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: target.depth_format,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: target.samples.max(1),
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: options,
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target.color_format,
                        blend: Some(BLEND),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            marks: pipeline("viewer marks", "vs_mark", "fs_mark", &marks_buffers),
            glow: pipeline("viewer next touch", "vs_glow", "fs_glow", &[]),
        }
    }
}

/// A draw of the overlays, which `paint` records.
pub(crate) enum OverlayOp {
    /// Moves of a chunk of a cached toolpath (`MoveBuffer::chunks[chunk]`) through the paths
    /// pipeline, in the chunk's own numbering: a ghost, a suppressed operation or a selected
    /// range.
    Path {
        key: usize,
        chunk: usize,
        moves: Range<u32>,
        slot: u32,
    },
    /// A tool part's mesh through the opaque solids pipeline.
    Tool {
        key: usize,
        slot: u32,
    },
    Marks {
        slot: u32,
    },
    Glow {
        slot: u32,
    },
}

/// The overlay layers a view last built, held so their addresses stay theirs.
#[derive(Default)]
struct Built {
    marks: Option<Arc<Vec<Mark>>>,
    ghosts: Option<Arc<Vec<Toolpath>>>,
    suppressed: Option<Arc<Vec<Toolpath>>>,
    tools: Option<Arc<Vec<ToolSolid>>>,
}

/// A ghost or suppressed operation of a view's layer: its moves' cache key, placement, count and
/// opacity.
struct GhostItem {
    key: usize,
    placement: Mat4,
    count: u32,
    opacity: f32,
}

/// The items of a layer of moves, uploading those not cached yet.
fn ghost_items(
    device: &wgpu::Device,
    layer: &[Toolpath],
    moves: &mut HashMap<usize, MoveBuffer>,
) -> Vec<GhostItem> {
    layer
        .iter()
        .map(|path| {
            let key = paths::key(path);
            if moves.get(&key).is_none_or(|m| !m.holds(path)) {
                moves.insert(key, MoveBuffer::new(device, path));
            }
            GhostItem {
                key,
                placement: path.placement,
                count: moves.get(&key).map_or(0, |m| m.count),
                opacity: path.opacity.clamp(0.0, 1.0),
            }
        })
        .collect()
}

/// One view's overlays on the GPU.
#[derive(Default)]
pub(crate) struct ViewOverlays {
    built: Built,
    marks: Option<(wgpu::Buffer, u32)>,
    ghosts: Vec<GhostItem>,
    suppressed: Vec<GhostItem>,
    /// Each tool part's mesh key and part.
    tools: Vec<(usize, ToolPart)>,
}

impl ViewOverlays {
    /// Rebuilds the layers of `scene` whose `Arc` is new, uploading new moves and meshes into the
    /// shared caches. True when the caches may hold what no view uses.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        meshes: &mut HashMap<usize, MeshEntry>,
        moves: &mut HashMap<usize, MoveBuffer>,
    ) -> bool {
        let mut evict = false;
        if !same(&self.built.marks, &scene.marks) {
            let marks: Vec<MarkInstance> = scene.marks.iter().map(mark_instance).collect();
            self.marks = (!marks.is_empty()).then(|| {
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("viewer marks"),
                    contents: bytemuck::cast_slice(&marks),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                (buffer, u32::try_from(marks.len()).unwrap_or(u32::MAX))
            });
            self.built.marks = Some(scene.marks.clone());
        }
        if !same(&self.built.ghosts, &scene.ghosts) {
            self.ghosts = ghost_items(device, &scene.ghosts, moves);
            self.built.ghosts = Some(scene.ghosts.clone());
            evict = true;
        }
        if !same(&self.built.suppressed, &scene.suppressed) {
            self.suppressed = ghost_items(device, &scene.suppressed, moves);
            self.built.suppressed = Some(scene.suppressed.clone());
            evict = true;
        }
        if !same(&self.built.tools, &scene.tools) {
            self.tools = scene
                .tools
                .iter()
                .map(|tool| {
                    let key = solids::key(&tool.mesh);
                    meshes.entry(key).or_insert_with(|| MeshEntry::new(device, &tool.mesh));
                    (key, tool.part)
                })
                .collect();
            self.built.tools = Some(scene.tools.clone());
            evict = true;
        }
        evict
    }

    /// The mesh keys its layers use.
    pub fn mesh_keys(&self) -> impl Iterator<Item = usize> + '_ {
        self.tools.iter().map(|(key, _)| *key)
    }

    /// The move keys its layers use.
    pub fn move_keys(&self) -> impl Iterator<Item = usize> + '_ {
        self.ghosts.iter().chain(&self.suppressed).map(|ghost| ghost.key)
    }

    /// The ghosts, faint and without rapids, under the toolpaths.
    pub fn record_ghosts(
        &self,
        r: &mut Recorder,
        input: &RenderInput<'_>,
        moves: &HashMap<usize, MoveBuffer>,
    ) {
        let palette = &input.look.palette;
        let ppp = input.target.pixels_per_point.max(0.25);
        let colour = palette.suppressed.faded(GHOST.0).to_srgb_f32();
        for ghost in &self.ghosts {
            let Some(buffer) = moves.get(&ghost.key).filter(|_| ghost.count > 0) else { continue };
            let base = PathDraw {
                placement: mat(ghost.placement),
                kind_colour: [colour; 8],
                ahead_colour: [0.0; 4],
                widths: [(GHOST.1 * ppp).max(1.0), 0.0, 1.0, 0.0],
                play: [1, -1, -1, 0],
                pass: [0; 4],
            };
            for (c, chunk) in buffer.chunks.iter().enumerate() {
                let slot = r.block(Block::Path(PathDraw { pass: [0, chunk.first, 0, 0], ..base }));
                let op = OverlayOp::Path { key: ghost.key, chunk: c, moves: 0..chunk.count, slot };
                r.ops.push(Op::Overlay(op));
            }
        }
    }

    /// The selected suppressed operations, as toolpaths are drawn (by kind, at their opacity),
    /// under the toolpaths.
    pub fn record_suppressed(
        &self,
        r: &mut Recorder,
        input: &RenderInput<'_>,
        moves: &HashMap<usize, MoveBuffer>,
    ) {
        let palette = &input.look.palette;
        let ppp = input.target.pixels_per_point.max(0.25);
        for path in &self.suppressed {
            let Some(buffer) = moves.get(&path.key).filter(|_| path.count > 0) else { continue };
            let base = PathDraw {
                placement: mat(path.placement),
                kind_colour: kind_colours(palette, path.opacity),
                ahead_colour: [0.0; 4],
                widths: [path_width(ppp), 0.0, 1.0, 0.0],
                play: [if input.look.show_rapids { 0 } else { 1 }, -1, -1, 0],
                pass: [0; 4],
            };
            for (c, chunk) in buffer.chunks.iter().enumerate() {
                let slot = r.block(Block::Path(PathDraw { pass: [0, chunk.first, 0, 0], ..base }));
                let op = OverlayOp::Path { key: path.key, chunk: c, moves: 0..chunk.count, slot };
                r.ops.push(Op::Overlay(op));
            }
        }
    }

    /// The selected moves of the toolpaths `paths` lists (their cache key, placement and count),
    /// over them as they are drawn, at the toolpath's selected opacity; during a playback, only
    /// those made. A range is drawn chunk by chunk.
    pub fn record_ranges(
        &self,
        r: &mut Recorder,
        input: &RenderInput<'_>,
        paths: &[(usize, Mat4, u32)],
        moves: &HashMap<usize, MoveBuffer>,
    ) {
        let (palette, live) = (&input.look.palette, input.live);
        let ppp = input.target.pixels_per_point.max(0.25);
        for range in input.scene.ranges.iter() {
            let PathRange { toolpath, start, end } = *range;
            let Some(&(key, placement, count)) = paths.get(toolpath) else { continue };
            let opacity = input.scene.toolpaths.get(toolpath).map_or(1.0, |path| path.selected_opacity);
            let end = end.min(count);
            if start >= end {
                continue;
            }
            // Moves still to come show not at all: the coming opacity is 0.
            let revealed = live
                .playback
                .filter(|play| play.toolpath == toolpath)
                .map_or(-1, |play| i32::try_from(play.revealed.min(count)).unwrap_or(i32::MAX));
            let Some(buffer) = moves.get(&key) else { continue };
            let base = PathDraw {
                placement: mat(placement),
                kind_colour: kind_colours(palette, opacity.clamp(0.0, 1.0)),
                ahead_colour: [0.0; 4],
                widths: [path_width(ppp), 0.0, 0.0, 0.0],
                play: [if input.look.show_rapids { 0 } else { 1 }, revealed, -1, 0],
                pass: [0; 4],
            };
            for (c, chunk) in buffer.chunks.iter().enumerate() {
                let (from, to) = (start.max(chunk.first), end.min(chunk.first + chunk.count));
                if from >= to {
                    continue;
                }
                let slot = r.block(Block::Path(PathDraw { pass: [0, chunk.first, 0, 0], ..base }));
                let local = from - chunk.first..to - chunk.first;
                r.ops.push(Op::Overlay(OverlayOp::Path { key, chunk: c, moves: local, slot }));
            }
        }
    }

    /// The tool on show and the standing tools, among the opaque solids. A standing tool over
    /// an entry cone stands just above it: the cone keeps its size on screen, so how far up that
    /// is follows the zoom.
    pub fn record_tool(&self, r: &mut Recorder, input: &RenderInput<'_>) {
        if let Some(tool) = input.live.tool {
            self.record_tool_at(r, input, tool.first, tool.count, tool.tip);
        }
        let height = {
            let ppp = input.target.pixels_per_point.max(0.25);
            input.target.viewport_px[1].max(1) as f32 / ppp
        };
        for stand in input.scene.standing.iter().take(MAX_STANDING) {
            let lift = match stand.over_cone {
                true => (cones::HEIGHT + STAND_GAP) * input.camera.world_per_point_at(stand.at, height),
                false => 0.0,
            };
            self.record_tool_at(r, input, stand.first, stand.count, stand.at + Vec3::Z * lift);
        }
    }

    /// `count` tool parts from `first`, their tip at `tip`, drawn as the other solids are: a
    /// model in its own colours, and in the edges style with its edges.
    fn record_tool_at(&self, r: &mut Recorder, input: &RenderInput<'_>, first: u32, count: u32, tip: Vec3) {
        let palette = &input.look.palette;
        let model = Mat4::from_translation(tip);
        let parts = self.tools.iter().skip(first as usize).take(count as usize);
        for &(key, part) in parts {
            let (colour, (metallic, roughness), own_colours) = match part {
                ToolPart::Flutes => (palette.cut, FLUTES, 0.0),
                ToolPart::Shaft => (palette.tool_shaft, SHAFT, 0.0),
                ToolPart::Model => (palette.tool_shaft, SHAFT, 1.0),
            };
            let [red, green, blue, _] = colour.to_linear_f32();
            let slot = r.block(Block::Solid(SolidDraw {
                model: mat(model),
                normal_matrix: mat(model.inverse().transpose()),
                albedo: [red, green, blue, 1.0],
                params: [metallic, roughness, 0.0, own_colours],
                tint: [0.0; 4],
                coat: [0.0; 4],
                emission: [0.0; 4],
            }));
            r.ops.push(Op::Overlay(OverlayOp::Tool { key, slot }));
            if input.look.style == VisualStyle::Edges {
                let slot = r.block(Block::Edge(EdgeDraw {
                    model: mat(model),
                    normal_matrix: mat(model.inverse().transpose()),
                    params: [edge_bias(input.camera), 0.0, 0.0, 0.0],
                    colour: [0.0; 4],
                }));
                r.ops.push(Op::Edges { shape: Shape::Mesh(key), slot });
            }
        }
    }

    /// The marks, then the next touch's glow, over everything.
    pub fn record_marks(&self, r: &mut Recorder, input: &RenderInput<'_>) {
        let live = input.live;
        if self.marks.is_some() {
            let play = match live.playback {
                Some(play) => {
                    let at = play.current.map_or(play.revealed, |current| current.index);
                    [
                        i32::try_from(play.toolpath).unwrap_or(i32::MAX),
                        i32::try_from(at).unwrap_or(i32::MAX),
                        0,
                        0,
                    ]
                }
                None => [-1, 0, 0, 0],
            };
            let slot = r.block(Block::Overlay(OverlayDraw {
                play,
                centre: [0.0; 4],
                normal: [0.0; 4],
                colour: [0.0; 4],
            }));
            r.ops.push(Op::Overlay(OverlayOp::Marks { slot }));
        }
        if let Some(touch) = live.touch {
            let [w, h] = input.target.viewport_px.map(|v| v.max(1) as f32);
            let ppp = input.target.pixels_per_point.max(0.25);
            let size = Vec2::new(w, h) / ppp;
            let half = GLOW_SIZE * 0.5 * input.camera.world_per_point_at(touch.at, size.y);
            let slot = r.block(Block::Overlay(OverlayDraw {
                play: [0; 4],
                centre: touch.at.extend(half).to_array(),
                normal: touch.normal.extend(0.0).to_array(),
                colour: input.look.palette.glow.to_srgb_f32(),
            }));
            r.ops.push(Op::Overlay(OverlayOp::Glow { slot }));
        }
    }

    /// Records `op` into `pass`.
    pub fn paint(
        &self,
        op: &OverlayOp,
        gpu: &crate::ViewerGpu,
        draws: &wgpu::BindGroup,
        pass: &mut wgpu::RenderPass<'static>,
    ) {
        match op {
            OverlayOp::Path { key, chunk, moves, slot } => {
                let Some(chunk) = gpu.moves.get(key).and_then(|m| m.chunks.get(*chunk)) else { return };
                let buffer = &chunk.buffer;
                pass.set_pipeline(&gpu.pipelines.paths);
                pass.set_bind_group(1, draws, &[*slot]);
                pass.set_vertex_buffer(0, gpu.corners.slice(..));
                pass.set_vertex_buffer(1, buffer.slice(..));
                pass.draw(0..6, moves.clone());
            }
            OverlayOp::Tool { key, slot } => {
                let Some(entry) = gpu.meshes.get(key) else { return };
                pass.set_pipeline(&gpu.pipelines.solids_opaque);
                pass.set_bind_group(1, draws, &[*slot]);
                pass.set_vertex_buffer(0, entry.mesh.vertices.slice(..));
                pass.set_index_buffer(entry.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..entry.mesh.index_count, 0, 0..1);
            }
            OverlayOp::Marks { slot } => {
                let Some((buffer, count)) = &self.marks else { return };
                pass.set_pipeline(&gpu.overlays.marks);
                pass.set_bind_group(1, draws, &[*slot]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
            OverlayOp::Glow { slot } => {
                pass.set_pipeline(&gpu.overlays.glow);
                pass.set_bind_group(1, draws, &[*slot]);
                pass.draw(0..6, 0..1);
            }
        }
    }
}

/// A mark as the shader takes it.
fn mark_instance(mark: &Mark) -> MarkInstance {
    let (style, custom) = lines::style_slot(mark.style);
    // The radius is in millimetres for a mark lying face up and in points for a point.
    let (shape, radius) = match mark.shape {
        MarkShape::Dot { radius } => (0, radius),
        MarkShape::Ring { radius } => (1, radius),
        MarkShape::Point => (2, POINT_RADIUS),
    };
    let as_u32 = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    let (shown, toolpath, window) = match mark.shown {
        Shown::Always => (0, 0, [0, 0]),
        Shown::From { toolpath, at } => (1, as_u32(toolpath), [at, u32::MAX]),
        Shown::During { toolpath, from, until } => (2, as_u32(toolpath), [from, until]),
    };
    MarkInstance {
        centre: mark.centre.to_array(),
        radius: radius.max(0.0),
        info: [style, shape, shown, toolpath],
        window: window.map(|v| v.min(i32::MAX as u32)),
        opacity: mark.opacity.clamp(0.0, 1.0),
        custom,
    }
}
