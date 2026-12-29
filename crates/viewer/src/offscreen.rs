//! Rendering a scene into a picture of its own instead of the window: the simulated camera (P15),
//! and the probing strategies' pictures (P18).
//!
//! A picture is a view like the window's, under a [`ViewKey`] of its own (never one a window view
//! uses), drawn by the same pipelines into a texture of the window's formats. Two ways to use it:
//!
//! - **Each frame, inside egui-wgpu's paint callback** (the simulated camera): in `prepare`,
//!   [`ViewerGpu::render_offscreen_to`] draws the picture and hands back the command buffer to
//!   return from `prepare`; in `paint`, [`ViewerGpu::paint_offscreen`] stretches the picture over
//!   the callback's rect. [`ViewerGpu::offscreen_view`] gives the texture instead, for
//!   `egui_wgpu::Renderer::register_native_texture`. [`ViewerGpu::forget_offscreen`] frees it.
//! - **Once, as an image** (strategy pictures): [`ViewerGpu::render_offscreen`] draws, waits
//!   for the GPU and reads the picture back as sRGB bytes, for an `egui::ColorImage`. It blocks
//!   until the GPU is done, so it is for pictures made once, not every frame.
//!
//! The camera is the window's orbit camera, or a [`Lens`]: a perspective camera at a point,
//! looking at another, as a machine's camera is mounted.

use std::collections::HashMap;

use openspindle_scene::{LiveOverlay, Look, Mat4, OrbitCamera, Projection, Scene, Vec3};

use crate::frame::frame_uniform;
use crate::record::mat;
use crate::{GL_TO_WGPU, RenderInput, Target, ViewKey, ViewerGpu, lines};

/// The lens's clipping distances, millimetres.
const LENS_NEAR: f32 = 1.0;
const LENS_FAR: f32 = 4000.0;
/// The key `render_offscreen` draws under while it makes an image.
const IMAGE_KEY: ViewKey = ViewKey(u64::MAX);

/// A perspective camera fixed in the scene: where it is, what it looks at, which way is up, and
/// its picture's vertical field of view in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y: f32,
}

impl Lens {
    /// World to clip (GL's depth range) for a picture `aspect` (width / height) wide.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        // gluPerspective and gluLookAt, right-handed.
        let f = 1.0 / (self.fov_y.clamp(1.0, 170.0).to_radians() * 0.5).tan();
        let (near, far) = (LENS_NEAR, LENS_FAR);
        let projection = Mat4::from_cols_array(&[
            f / aspect.max(1e-3),
            0.0,
            0.0,
            0.0, //
            0.0,
            f,
            0.0,
            0.0, //
            0.0,
            0.0,
            (far + near) / (near - far),
            -1.0, //
            0.0,
            0.0,
            2.0 * far * near / (near - far),
            0.0,
        ]);
        let forward = (self.target - self.eye).normalize_or(Vec3::NEG_Y);
        let side = forward.cross(self.up).normalize_or(Vec3::X);
        let up = side.cross(forward);
        let view = Mat4::from_cols_array(&[
            side.x,
            up.x,
            -forward.x,
            0.0, //
            side.y,
            up.y,
            -forward.y,
            0.0, //
            side.z,
            up.z,
            -forward.z,
            0.0, //
            -side.dot(self.eye),
            -up.dot(self.eye),
            forward.dot(self.eye),
            1.0,
        ]);
        projection * view
    }

    /// The orbit camera at the same eye looking the same way (what the viewer's draw order reads:
    /// the eye and the direction it looks).
    fn as_orbit(&self) -> OrbitCamera {
        let offset = self.eye - self.target;
        let back = offset.normalize_or(Vec3::Z);
        OrbitCamera {
            target: self.target,
            yaw: back.x.atan2(-back.y).to_degrees(),
            pitch: back.z.clamp(-1.0, 1.0).asin().to_degrees(),
            distance: offset.length().max(1.0),
            zoom: 1.0,
            projection: Projection::Orthographic,
        }
    }
}

/// How a picture looks at the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OffscreenCamera {
    /// As the window's views do (orthographic).
    Orbit(OrbitCamera),
    Lens(Lens),
}

/// What an offscreen render draws: a scene, from a camera, at a size in pixels.
#[derive(Debug, Clone, Copy)]
pub struct OffscreenInput<'a> {
    pub scene: &'a Scene,
    pub camera: OffscreenCamera,
    pub look: &'a Look,
    /// Playback, hover and highlight; `LiveOverlay::default()` for none.
    pub live: &'a LiveOverlay,
    pub size_px: [u32; 2],
    /// How many pixels a point is: line widths are in points.
    pub pixels_per_point: f32,
}

/// A rendered image: straight-alpha sRGB bytes, row by row from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffscreenImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Why an offscreen render gave no image.
#[derive(Debug, thiserror::Error)]
pub enum OffscreenError {
    #[error("a picture {0} × {1} pixels cannot be drawn")]
    Size(u32, u32),
    #[error("the picture's colour format {0:?} cannot be read back")]
    Format(wgpu::TextureFormat),
    #[error("the picture could not be read back: {0}")]
    Readback(String),
}

/// The pictures and what draws them into the window's pass.
#[derive(Default)]
pub(crate) struct Offscreen {
    pictures: HashMap<ViewKey, Picture>,
    blit: Option<Blit>,
}

/// One picture's textures: drawn into `samples`-sampled ones, resolved into `picture`.
struct Picture {
    size: [u32; 2],
    picture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The multisampled colour target, when the window's pass is multisampled.
    msaa: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    /// `view` and the sampler, for `paint_offscreen`.
    group: wgpu::BindGroup,
}

/// The pipeline that stretches a picture over the window pass's viewport.
struct Blit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

const BLIT: &str = r"
struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    return textureSample(picture, picture_sampler, i.uv);
}
";

impl ViewerGpu {
    /// Draws `input` into the picture `key` names (made, or remade at a new size, as needed) and
    /// returns the commands that do it: submit them, or return them from egui-wgpu's `prepare`.
    /// `key` is a view of its own, apart from the window's views.
    pub fn render_offscreen_to(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: ViewKey,
        input: &OffscreenInput<'_>,
    ) -> Result<wgpu::CommandBuffer, OffscreenError> {
        let [width, height] = input.size_px;
        let max = device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(OffscreenError::Size(width, height));
        }
        let orbit = match input.camera {
            OffscreenCamera::Orbit(camera) => camera,
            OffscreenCamera::Lens(lens) => lens.as_orbit(),
        };
        let render = RenderInput {
            scene: input.scene,
            camera: &orbit,
            look: input.look,
            live: input.live,
            target: Target { viewport_px: input.size_px, pixels_per_point: input.pixels_per_point },
            draw_ids: false,
        };
        self.prepare(device, queue, key, &render);
        if let OffscreenCamera::Lens(lens) = input.camera
            && let Some(state) = self.views.get(&key)
        {
            let frame = lens_frame(&render, &lens);
            queue.write_buffer(&state.frame, 0, bytemuck::bytes_of(&frame));
        }

        let blit = self.offscreen.blit.get_or_insert_with(|| Blit::new(device, self.target));
        let fresh = self.offscreen.pictures.get(&key).is_none_or(|p| p.size != input.size_px);
        if fresh {
            let picture = Picture::new(device, self.target, blit, input.size_px);
            self.offscreen.pictures.insert(key, picture);
        }
        let Some(picture) = self.offscreen.pictures.get(&key) else {
            return Err(OffscreenError::Size(width, height));
        };

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("viewer offscreen") });
        {
            let (view, resolve_target) = match &picture.msaa {
                Some(msaa) => (msaa, Some(&picture.view)),
                None => (&picture.view, None),
            };
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viewer offscreen"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &picture.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.paint(key, &mut pass);
        }
        Ok(encoder.finish())
    }

    /// Stretches the picture `key` names over `pass`'s viewport (egui-wgpu's paint callback sets
    /// it to the callback's rect); nothing before it was rendered.
    pub fn paint_offscreen(&self, key: ViewKey, pass: &mut wgpu::RenderPass<'static>) {
        let (Some(blit), Some(picture)) = (&self.offscreen.blit, self.offscreen.pictures.get(&key)) else {
            return;
        };
        pass.set_pipeline(&blit.pipeline);
        pass.set_bind_group(0, &picture.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The picture `key` names, as last rendered, in the window's colour format.
    pub fn offscreen_view(&self, key: ViewKey) -> Option<&wgpu::TextureView> {
        self.offscreen.pictures.get(&key).map(|p| &p.view)
    }

    /// Drops the picture `key` names and its view's state.
    pub fn forget_offscreen(&mut self, key: ViewKey) {
        self.offscreen.pictures.remove(&key);
        self.forget(key);
    }

    /// Draws `input` into an image of its own: renders, waits for the GPU and reads the picture
    /// back. Blocks the calling thread until the GPU is done.
    pub fn render_offscreen(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &OffscreenInput<'_>,
    ) -> Result<OffscreenImage, OffscreenError> {
        let result = self.read_back(device, queue, input);
        self.forget_offscreen(IMAGE_KEY);
        result
    }

    fn read_back(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: &OffscreenInput<'_>,
    ) -> Result<OffscreenImage, OffscreenError> {
        use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
        let format = self.target.color_format;
        let bgra = match format {
            Bgra8Unorm | Bgra8UnormSrgb => true,
            Rgba8Unorm | Rgba8UnormSrgb => false,
            other => return Err(OffscreenError::Format(other)),
        };
        let draw = self.render_offscreen_to(device, queue, IMAGE_KEY, input)?;
        let Some(picture) = self.offscreen.pictures.get(&IMAGE_KEY) else {
            return Err(OffscreenError::Readback("the picture was not made".to_owned()));
        };
        let [width, height] = picture.size;
        let row =
            (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer offscreen readback"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("viewer offscreen readback"),
        });
        encoder.copy_texture_to_buffer(
            picture.picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        queue.submit([draw, encoder.finish()]);

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| OffscreenError::Readback(e.to_string()))?;
        match rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(OffscreenError::Readback(error.to_string())),
            Err(error) => return Err(OffscreenError::Readback(error.to_string())),
        }
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        {
            let mapped = slice.get_mapped_range().map_err(|e| OffscreenError::Readback(e.to_string()))?;
            for line in mapped.chunks(row as usize).take(height as usize) {
                for &[r, g, b, a] in line.as_chunks::<4>().0.iter().take(width as usize) {
                    rgba.extend_from_slice(&if bgra { [b, g, r, a] } else { [r, g, b, a] });
                }
            }
        }
        buffer.unmap();
        Ok(OffscreenImage { width, height, rgba })
    }
}

/// The frame uniform of a view through `lens`: as the orbit camera's, with the lens's projection,
/// eye, lights and edge width.
fn lens_frame(input: &RenderInput<'_>, lens: &Lens) -> crate::uniforms::FrameUniform {
    let mut frame = frame_uniform(input);
    let ppp = input.target.pixels_per_point.max(0.25);
    let [w, h] = input.target.viewport_px.map(|v| v.max(1) as f32);
    frame.view_proj = mat(GL_TO_WGPU * lens.view_projection(w / h));
    frame.eye = lens.eye.extend(1.0).to_array();
    // Perspective: back to the eye differs from point to point.
    let forward = (lens.target - lens.eye).normalize_or(Vec3::NEG_Z);
    let right = forward.cross(lens.up).normalize_or(Vec3::X);
    frame.back = (-forward).extend(0.0).to_array();
    crate::lights::turn_lights(&mut frame, input, right, right.cross(forward), -forward);
    // Millimetres a point covers where the lens looks.
    let distance = (lens.target - lens.eye).length();
    let mm_per_point = 2.0 * distance * (lens.fov_y.to_radians() * 0.5).tan() / (h / ppp);
    let edge = (crate::EDGE_WIDTH.0 / mm_per_point.max(1e-6)).clamp(crate::EDGE_WIDTH.1, crate::EDGE_WIDTH.2);
    frame.style_width = lines::style_widths(edge);
    frame.edge_bias = crate::EDGE_LIFT / (LENS_FAR - LENS_NEAR);
    frame
}

impl Blit {
    fn new(device: &wgpu::Device, target: crate::GpuTarget) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer offscreen blit"),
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer offscreen blit"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer offscreen blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer offscreen blit"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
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
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target.color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viewer offscreen blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, layout, sampler }
    }
}

impl Picture {
    fn new(device: &wgpu::Device, target: crate::GpuTarget, blit: &Blit, size: [u32; 2]) -> Self {
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texture = |label: &str, format: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let samples = target.samples.max(1);
        let picture = texture(
            "viewer offscreen picture",
            target.color_format,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
        let msaa = (samples > 1).then(|| {
            texture(
                "viewer offscreen msaa",
                target.color_format,
                samples,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&wgpu::TextureViewDescriptor::default())
        });
        let depth = texture(
            "viewer offscreen depth",
            target.depth_format,
            samples,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer offscreen picture"),
            layout: &blit.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&blit.sampler) },
            ],
        });
        Self { size, picture, view, msaa, depth, group }
    }
}
