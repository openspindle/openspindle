//! The toolpaths' entry and exit cones (cones.wgsl): one cone mesh, built once, drawn an
//! instance a cone over each toolpath's moves, the same size on screen whatever the camera
//! (the window's orthographic one or a lens's perspective). Each view uploads its toolpaths'
//! cones when its toolpath layer is new; a frame only writes a uniform block a toolpath. They
//! are not picked and have no edges.

use std::f32::consts::TAU;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytemuck::{Pod, Zeroable};
use openspindle_scene::{ConeKind, Scene, Toolpath};
use wgpu::util::DeviceExt;

use crate::pipelines::Pipelines;
use crate::record::{Block, Op, Recorder, mat};
use crate::uniforms::{DRAW_BLOCK, Mat};
use crate::view::same;
use crate::{GpuTarget, RenderInput, ViewerError};

const COMMON: &str = include_str!("shaders/common.wgsl");
const SOURCE: &str = include_str!("shaders/cones.wgsl");

/// A cone's height on screen, points, and its base's radius as a share of the height.
pub(crate) const HEIGHT: f32 = 14.0;
const RADIUS: f32 = 0.28;
/// How many sides the cone is drawn with.
const SIDES: usize = 24;

/// Straight alpha over what is there, keeping the target's alpha (as the other draws).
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

/// cones.wgsl's `ConeDraw`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ConeDraw {
    placement: Mat,
    entry: [f32; 4],
    exit: [f32; 4],
    touch: [f32; 4],
    size: [f32; 4],
}

const _: () = assert!(size_of::<ConeDraw>() as u64 <= DRAW_BLOCK);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ConeInstance {
    at: [f32; 3],
    kind: u32,
    towards: [f32; 3],
}

const VERTEX: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
const INSTANCE: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![2 => Float32x3, 3 => Uint32, 4 => Float32x3];

/// The pipeline and the cone mesh, built once with the others.
pub(crate) struct ConeGpu {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    count: u32,
}

impl ConeGpu {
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
            label: Some("viewer cones"),
            bind_group_layouts: &[Some(&pipelines.frame_layout), Some(&pipelines.draw_layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer cones"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{SOURCE}").into()),
        });
        let encode = if target.color_format.is_srgb() { 0.0 } else { 1.0 };
        let constants = [("ENCODE_SRGB", encode)];
        let options = wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<ConeInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &INSTANCE,
            }),
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer cones"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: options.clone(),
                buffers: &buffers,
            },
            // Every cone is the mesh turned (an exit one half a turn), never mirrored, so its far
            // side is culled: the mesh winds clockwise seen from outside. Drawn over everything,
            // as the toolpaths are, so a touch inside the stock shows.
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Cw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: target.depth_format,
                depth_write_enabled: Some(true),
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
                entry_point: Some("fs"),
                compilation_options: options,
                targets: &[Some(wgpu::ColorTargetState {
                    format: target.color_format,
                    blend: Some(BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let mesh = cone();
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer cone"),
            contents: bytemuck::cast_slice(&mesh),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self { pipeline, vertices, count: u32::try_from(mesh.len()).unwrap_or(0) }
    }
}

/// The unit cone as triangles: its tip at the origin, its base a radius `RADIUS` circle at
/// height 1, the sides' normals facing out and the base's up.
fn cone() -> Vec<Vertex> {
    let mut out = Vec::with_capacity(SIDES * 6);
    let rim = |angle: f32| [RADIUS * angle.cos(), RADIUS * angle.sin(), 1.0];
    // Out from the side at `angle`: across the cone's axis, and down as much as it widens.
    let side = |angle: f32| {
        let n = [angle.cos(), angle.sin(), -RADIUS];
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|c| c / length)
    };
    for i in 0..SIDES {
        let (a, b) = (i as f32 / SIDES as f32 * TAU, (i + 1) as f32 / SIDES as f32 * TAU);
        let middle = (a + b) * 0.5;
        out.push(Vertex { position: [0.0; 3], normal: side(middle) });
        out.push(Vertex { position: rim(a), normal: side(a) });
        out.push(Vertex { position: rim(b), normal: side(b) });
        let up = [0.0, 0.0, 1.0];
        out.push(Vertex { position: [0.0, 0.0, 1.0], normal: up });
        out.push(Vertex { position: rim(b), normal: up });
        out.push(Vertex { position: rim(a), normal: up });
    }
    out
}

/// A view's cones: each toolpath's instance buffer (`None` for one without cones), in
/// `Scene::toolpaths` order.
#[derive(Default)]
pub(crate) struct ViewCones {
    built: Option<Arc<Vec<Toolpath>>>,
    paths: Vec<Option<(wgpu::Buffer, u32)>>,
}

impl ViewCones {
    /// Uploads the cones of `scene`'s toolpaths when its toolpath layer is new.
    pub fn update(&mut self, device: &wgpu::Device, scene: &Scene) {
        if same(&self.built, &scene.toolpaths) {
            return;
        }
        self.paths = scene
            .toolpaths
            .iter()
            .map(|path| {
                let cones: Vec<ConeInstance> = path
                    .cones
                    .iter()
                    .map(|cone| ConeInstance {
                        at: cone.at,
                        kind: match cone.kind {
                            ConeKind::Entry => 0,
                            ConeKind::Exit => 1,
                            ConeKind::Touch => 2,
                        },
                        towards: cone.towards,
                    })
                    .collect();
                (!cones.is_empty()).then(|| {
                    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("viewer cones"),
                        contents: bytemuck::cast_slice(&cones),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    (buffer, u32::try_from(cones.len()).unwrap_or(u32::MAX))
                })
            })
            .collect();
        self.built = Some(scene.toolpaths.clone());
    }

    /// One draw a toolpath with cones, in its toolpath's placement and opacity.
    pub fn record(&self, r: &mut Recorder, input: &RenderInput<'_>) {
        let palette = &input.look.palette;
        let ppp = input.target.pixels_per_point.max(0.25);
        for (index, (path, cones)) in input.scene.toolpaths.iter().zip(&self.paths).enumerate() {
            if cones.is_none() {
                continue;
            }
            let opacity = path.opacity.clamp(0.0, 1.0);
            let slot = r.block(Block::Cone(ConeDraw {
                placement: mat(path.placement),
                entry: palette.path_entry.faded(opacity).to_srgb_f32(),
                exit: palette.path_exit.faded(opacity).to_srgb_f32(),
                touch: palette.contact.faded(opacity).to_srgb_f32(),
                size: [HEIGHT * ppp, 0.0, 0.0, 0.0],
            }));
            r.ops.push(Op::Cones { path: index, slot });
        }
    }

    /// Records toolpath `path`'s cones into `pass`.
    pub fn paint(
        &self,
        gpu: &ConeGpu,
        path: usize,
        slot: u32,
        draws: &wgpu::BindGroup,
        pass: &mut wgpu::RenderPass<'static>,
    ) {
        let Some(Some((buffer, count))) = self.paths.get(path) else { return };
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(1, draws, &[slot]);
        pass.set_vertex_buffer(0, gpu.vertices.slice(..));
        pass.set_vertex_buffer(1, buffer.slice(..));
        pass.draw(0..gpu.count, 0..*count);
    }
}
