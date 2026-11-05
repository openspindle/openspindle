//! The render pipelines, built once for the target's formats and sample count.

use std::future::Future;
use std::num::NonZeroU64;
use std::task::{Context, Poll, Waker};

use crate::uniforms::{DRAW_BLOCK, FrameUniform};
use crate::{GpuTarget, ViewerError};

const COMMON: &str = include_str!("shaders/common.wgsl");

pub(crate) struct Pipelines {
    pub frame_layout: wgpu::BindGroupLayout,
    pub draw_layout: wgpu::BindGroupLayout,
    pub background: wgpu::RenderPipeline,
    /// The reference grid, hidden by nearer surfaces, writing no depth.
    pub grid: wgpu::RenderPipeline,
    /// Lines hidden by nearer surfaces, writing no depth (the work origin's axes, after their
    /// depth).
    pub lines_tested: wgpu::RenderPipeline,
    /// Lines over everything (overlays).
    pub lines_over: wgpu::RenderPipeline,
    /// Only the lines' depth, over everything: what is drawn after it hides them where it is
    /// nearer (the tool hides the work origin's axes).
    pub lines_depth: wgpu::RenderPipeline,
    /// The solids' edges, hidden by nearer surfaces, writing no depth.
    pub edges: wgpu::RenderPipeline,
    pub paths: wgpu::RenderPipeline,
    /// The toolpaths' id pass, into an id image (ids.rs): one sample, the first move nearest.
    pub path_ids: wgpu::RenderPipeline,
    pub solids_opaque: wgpu::RenderPipeline,
    pub solids_transparent: wgpu::RenderPipeline,
    /// A decal's picture and its sampler (group 2 of `decals`).
    pub decal_layout: wgpu::BindGroupLayout,
    /// Decals over their solid's faces: blended, drawn a little nearer the eye than the faces
    /// they lie on, writing no depth.
    pub decals: wgpu::RenderPipeline,
}

/// The vertex layouts: the segment quad's corners, a line instance, an edge, a move, a mesh
/// vertex.
const CORNER: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const LINE: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Uint32x4];
const EDGE: [wgpu::VertexAttribute; 5] =
    wgpu::vertex_attr_array![1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x3, 5 => Uint32];
const MOVE: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![1 => Float32x3, 2 => Float32x3, 3 => Uint32];
const VERTEX: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
const DECAL_VERTEX: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];

fn corners() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: 12,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &CORNER,
    }
}

/// Straight alpha over what is there, keeping the target's alpha.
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

/// What is there, unchanged: a draw of depth alone.
const KEEP: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// How one pipeline differs from the others.
struct Variant<'a> {
    label: &'a str,
    module: &'a wgpu::ShaderModule,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    blend: Option<wgpu::BlendState>,
    cull: Option<wgpu::Face>,
}

impl Pipelines {
    /// Builds every pipeline inside a validation error scope; a failure is the scope's error.
    pub fn new(device: &wgpu::Device, target: GpuTarget) -> Result<Self, ViewerError> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = Self::build(device, target);
        match ready(scope.pop()).flatten() {
            Some(error) => Err(ViewerError::Pipeline(error.to_string())),
            None => Ok(built),
        }
    }

    fn build(device: &wgpu::Device, target: GpuTarget) -> Self {
        let uniform = |dynamic: bool, size: u64| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: NonZeroU64::new(size),
            },
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer frame"),
            entries: &[uniform(false, size_of::<FrameUniform>() as u64)],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer draw"),
            entries: &[uniform(true, DRAW_BLOCK)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer"),
            bind_group_layouts: &[Some(&frame_layout), Some(&draw_layout)],
            immediate_size: 0,
        });
        let module = |label: &str, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{source}").into()),
            })
        };
        let background = module("viewer background", include_str!("shaders/background.wgsl"));
        let grid = module("viewer grid", include_str!("shaders/grid.wgsl"));
        let lines = module("viewer lines", include_str!("shaders/lines.wgsl"));
        let edges = module("viewer edges", include_str!("shaders/edges.wgsl"));
        let paths = module("viewer paths", include_str!("shaders/paths.wgsl"));
        let solids = module("viewer solids", include_str!("shaders/solids.wgsl"));

        // The shaders write sRGB-encoded values unless the target encodes them itself.
        let encode = if target.color_format.is_srgb() { 0.0 } else { 1.0 };
        let constants = [("ENCODE_SRGB", encode)];
        let pipeline = |v: Variant<'_>| {
            let options = wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(v.label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: v.module,
                    entry_point: Some("vs"),
                    compilation_options: options.clone(),
                    buffers: v.buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: v.cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: target.depth_format,
                    depth_write_enabled: Some(v.depth_write),
                    depth_compare: Some(v.depth_compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: target.samples.max(1),
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module: v.module,
                    entry_point: Some("fs"),
                    compilation_options: options,
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target.color_format,
                        blend: v.blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let line_buffers = [
            Some(corners()),
            Some(wgpu::VertexBufferLayout {
                array_stride: 56,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &LINE,
            }),
        ];
        let edge_buffers = [
            Some(corners()),
            Some(wgpu::VertexBufferLayout {
                array_stride: 52,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &EDGE,
            }),
        ];
        let move_buffers = [
            Some(corners()),
            Some(wgpu::VertexBufferLayout {
                array_stride: 28,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &MOVE,
            }),
        ];
        let mesh_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 40,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        })];
        let path_ids = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer toolpath ids"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &paths,
                entry_point: Some("vs_id"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &move_buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::ids::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &paths,
                entry_point: Some("fs_id"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::ids::FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let decal_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer decal picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let decal_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer decals"),
            bind_group_layouts: &[Some(&frame_layout), Some(&draw_layout), Some(&decal_layout)],
            immediate_size: 0,
        });
        let decal_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 32,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &DECAL_VERTEX,
        })];
        let decal_options = wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() };
        let decals = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer decals"),
            layout: Some(&decal_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &solids,
                entry_point: Some("vs_decal"),
                compilation_options: decal_options.clone(),
                buffers: &decal_buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            // Pulled towards the eye by a few depth steps and its slope, so that it wins over the
            // face it lies on and loses to anything in front.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: target.depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState { constant: -4, slope_scale: -2.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState {
                count: target.samples.max(1),
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &solids,
                entry_point: Some("fs_decal"),
                compilation_options: decal_options,
                targets: &[Some(wgpu::ColorTargetState {
                    format: target.color_format,
                    blend: Some(BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        use wgpu::CompareFunction::{Always, Less, LessEqual};
        Self {
            decal_layout,
            decals,
            path_ids,
            background: pipeline(Variant {
                label: "viewer background",
                module: &background,
                buffers: &[],
                depth_write: true,
                depth_compare: Always,
                blend: None,
                cull: None,
            }),
            grid: pipeline(Variant {
                label: "viewer grid",
                module: &grid,
                buffers: &[],
                depth_write: false,
                depth_compare: LessEqual,
                blend: Some(BLEND),
                cull: None,
            }),
            lines_tested: pipeline(Variant {
                label: "viewer lines (depth-tested)",
                module: &lines,
                buffers: &line_buffers,
                depth_write: false,
                depth_compare: LessEqual,
                blend: Some(BLEND),
                cull: None,
            }),
            lines_over: pipeline(Variant {
                label: "viewer lines (over everything)",
                module: &lines,
                buffers: &line_buffers,
                depth_write: false,
                depth_compare: Always,
                blend: Some(BLEND),
                cull: None,
            }),
            lines_depth: pipeline(Variant {
                label: "viewer lines (depth only)",
                module: &lines,
                buffers: &line_buffers,
                depth_write: true,
                depth_compare: Always,
                blend: Some(KEEP),
                cull: None,
            }),
            edges: pipeline(Variant {
                label: "viewer edges",
                module: &edges,
                buffers: &edge_buffers,
                depth_write: false,
                depth_compare: LessEqual,
                blend: Some(BLEND),
                cull: None,
            }),
            paths: pipeline(Variant {
                label: "viewer toolpaths",
                module: &paths,
                buffers: &move_buffers,
                depth_write: false,
                depth_compare: Always,
                blend: Some(BLEND),
                cull: None,
            }),
            solids_opaque: pipeline(Variant {
                label: "viewer solids (opaque)",
                module: &solids,
                buffers: &mesh_buffers,
                depth_write: true,
                depth_compare: Less,
                blend: None,
                cull: None,
            }),
            // Front faces only: the far faces seen through a
            // see-through solid would be lit as if they faced the eye.
            solids_transparent: pipeline(Variant {
                label: "viewer solids (transparent)",
                module: &solids,
                buffers: &mesh_buffers,
                depth_write: false,
                depth_compare: Less,
                blend: Some(BLEND),
                cull: Some(wgpu::Face::Back),
            }),
            frame_layout,
            draw_layout,
        }
    }
}

/// A future's output if it is ready at once (wgpu's native error scopes are), else `None`.
fn ready<F: Future>(future: F) -> Option<F::Output> {
    let mut future = std::pin::pin!(future);
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}
