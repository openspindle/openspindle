//! A view's state on the GPU: the layers it last built, its solids and toolpaths as it draws
//! them, and its buffers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use openspindle_mesh::{Aabb, Rgba};
use openspindle_scene::{LineStyle, Mat4, Scene, Segment, Solid, Toolpath, Vec3};

use crate::cones;
use crate::ids::{self, IdKey, Ids};
use crate::lines::{LineBuffer, LineInstance};
use crate::overlays::ViewOverlays;
use crate::paths::{self, MoveBuffer};
use crate::pipelines::Pipelines;
use crate::record::Recorder;
use crate::solids::{self, MeshEntry};
use crate::uniforms::{DRAW_BLOCK, FrameUniform};

/// The layers a view last built, held so their addresses stay theirs.
#[derive(Default)]
pub(crate) struct Built {
    pub(crate) solids: Option<Arc<Vec<Solid>>>,
    pub(crate) toolpaths: Option<Arc<Vec<Toolpath>>>,
    pub(crate) overlays: Option<Arc<Vec<Segment>>>,
}

/// Whether `layer` is the one last built.
pub(crate) fn same<T>(built: &Option<Arc<T>>, layer: &Arc<T>) -> bool {
    built.as_ref().is_some_and(|b| Arc::ptr_eq(b, layer))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A cached mesh, by its key.
    Mesh(usize),
    /// The unit cube.
    Box,
}

/// A solid of a view's layer.
pub(crate) struct SolidItem {
    pub(crate) shape: Shape,
    pub(crate) transform: Mat4,
    pub(crate) colour: Rgba,
    pub(crate) metallic: f32,
    pub(crate) roughness: f32,
    pub(crate) clearcoat: f32,
    pub(crate) clearcoat_roughness: f32,
    pub(crate) emission: Rgba,
    pub(crate) transparent: bool,
    pub(crate) edges: bool,
    /// Its mesh's parts drawn in their own colours (`Solid::own_colours`).
    pub(crate) own_colours: bool,
    /// Its centre in the scene, for drawing the transparent ones back to front.
    pub(crate) centre: Vec3,
    pub(crate) pick: Option<openspindle_scene::PickId>,
}

/// A toolpath of a view's layer.
pub(crate) struct PathItem {
    pub(crate) key: usize,
    pub(crate) placement: Mat4,
    pub(crate) opacity: f32,
    pub(crate) selected_opacity: f32,
    pub(crate) pick: Option<openspindle_scene::PickId>,
    pub(crate) count: u32,
}

/// One view's GPU state.
pub(crate) struct ViewGpu {
    pub(crate) frame: wgpu::Buffer,
    pub(crate) frame_group: wgpu::BindGroup,
    pub(crate) draws: wgpu::Buffer,
    pub(crate) draws_group: wgpu::BindGroup,
    /// How many draw slots `draws` has.
    capacity: u64,
    pub(crate) built: Built,
    pub(crate) overlays: LineBuffer,
    pub(crate) axes: LineBuffer,
    /// This frame's key light outlines (they turn with the view).
    pub(crate) lights: LineBuffer,
    pub(crate) solids: Vec<SolidItem>,
    pub(crate) paths: Vec<PathItem>,
    pub(crate) extras: ViewOverlays,
    pub(crate) cones: cones::ViewCones,
    /// Each toolpath's moves' cache key, placement and count, for the selected ranges.
    pub(crate) path_keys: Vec<(usize, Mat4, u32)>,
    pub(crate) recorder: Recorder,
    /// What the last frame showed, for the id pass (drawn only when a frame shows it again).
    pub(crate) last_key: Option<IdKey>,
    /// The id image and the texture it is drawn in (kept while the view's size stays).
    pub(crate) ids: Mutex<Option<Ids>>,
    id_texture: Option<IdTexture>,
}

/// The id pass's targets: the id image and its depth.
struct IdTexture {
    pub(crate) ids: wgpu::Texture,
    ids_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

impl ViewGpu {
    pub(crate) fn new(device: &wgpu::Device, pipelines: &Pipelines, stride: u64) -> Self {
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer frame"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer frame"),
            layout: &pipelines.frame_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        let capacity = 16;
        let (draws, draws_group) = draw_buffer(device, pipelines, stride, capacity);
        Self {
            frame,
            frame_group,
            draws,
            draws_group,
            capacity,
            built: Built::default(),
            overlays: LineBuffer::empty(),
            axes: LineBuffer::empty(),
            lights: LineBuffer::empty(),
            solids: Vec::new(),
            paths: Vec::new(),
            extras: ViewOverlays::default(),
            cones: cones::ViewCones::default(),
            path_keys: Vec::new(),
            recorder: Recorder::default(),
            last_key: None,
            ids: Mutex::new(None),
            id_texture: None,
        }
    }

    /// The frame the view's id image shows, if it has one.
    pub(crate) fn ids_key(&self) -> Option<IdKey> {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(Ids::key)
    }

    /// Draws the id pass the recorder holds into the view's id texture, submits it and starts
    /// reading the image back.
    pub(crate) fn draw_ids(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &Pipelines,
        corners: &wgpu::Buffer,
        moves: &HashMap<usize, MoveBuffer>,
        key: IdKey,
    ) {
        let [width, height] = key.viewport;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        if self.id_texture.as_ref().is_none_or(|t| t.ids.size() != size) {
            let texture = |label, format, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
            };
            let ids = texture("viewer ids", ids::FORMAT, wgpu::TextureUsages::COPY_SRC);
            let depth = texture("viewer ids depth", ids::DEPTH_FORMAT, wgpu::TextureUsages::empty());
            let ids_view = ids.create_view(&wgpu::TextureViewDescriptor::default());
            let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
            self.id_texture = Some(IdTexture { ids, ids_view, depth_view });
        }
        let Some(targets) = &self.id_texture else { return };
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("viewer ids") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer ids"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.ids_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipelines.path_ids);
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_vertex_buffer(0, corners.slice(..));
            for op in &self.recorder.id_ops {
                let Some(chunk) = moves.get(&op.key).and_then(|m| m.chunks.get(op.chunk)) else { continue };
                pass.set_bind_group(1, &self.draws_group, &[op.slot]);
                pass.set_vertex_buffer(1, chunk.buffer.slice(..));
                pass.draw(0..6, 0..op.count);
            }
        }
        let ids =
            Ids::read(device, &mut encoder, &targets.ids, key, std::mem::take(&mut self.recorder.firsts));
        queue.submit([encoder.finish()]);
        ids.map();
        *self.ids.lock().unwrap_or_else(PoisonError::into_inner) = Some(ids);
    }

    /// Makes room for `slots` draw blocks.
    pub(crate) fn reserve(&mut self, device: &wgpu::Device, pipelines: &Pipelines, stride: u64, slots: u64) {
        if slots > self.capacity {
            self.capacity = slots.next_power_of_two();
            (self.draws, self.draws_group) = draw_buffer(device, pipelines, stride, self.capacity);
        }
    }

    /// Rebuilds the layers whose `Arc` changed since this view's last frame, uploading new meshes
    /// and moves into the shared caches. True when the caches may hold what no view uses.
    pub(crate) fn update(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        meshes: &mut HashMap<usize, MeshEntry>,
        moves: &mut HashMap<usize, MoveBuffer>,
    ) -> bool {
        let mut evict = false;
        if !same(&self.built.overlays, &scene.overlays) {
            let (axes, others): (Vec<&Segment>, Vec<&Segment>) = scene
                .overlays
                .iter()
                .partition(|s| matches!(s.style, LineStyle::AxisX | LineStyle::AxisY | LineStyle::AxisZ));
            let lines =
                |segments: Vec<&Segment>| segments.into_iter().map(LineInstance::overlay).collect::<Vec<_>>();
            self.overlays = LineBuffer::new(device, "viewer overlays", &lines(others));
            self.axes = LineBuffer::new(device, "viewer axes", &lines(axes));
            self.built.overlays = Some(scene.overlays.clone());
        }
        if !same(&self.built.solids, &scene.solids) {
            self.solids = scene.solids.iter().map(|s| solid_item(device, s, meshes)).collect();
            self.built.solids = Some(scene.solids.clone());
            evict = true;
        }
        if !same(&self.built.toolpaths, &scene.toolpaths) {
            self.paths = scene
                .toolpaths
                .iter()
                .map(|path| {
                    let key = paths::key(path);
                    if moves.get(&key).is_none_or(|m| !m.holds(path)) {
                        moves.insert(key, MoveBuffer::new(device, path));
                    }
                    PathItem {
                        key,
                        placement: path.placement,
                        opacity: path.opacity.clamp(0.0, 1.0),
                        selected_opacity: path.selected_opacity.clamp(0.0, 1.0),
                        pick: path.pick,
                        count: moves.get(&key).map_or(0, |m| m.count),
                    }
                })
                .collect();
            self.built.toolpaths = Some(scene.toolpaths.clone());
            self.path_keys = self.paths.iter().map(|p| (p.key, p.placement, p.count)).collect();
            evict = true;
        }
        evict |= self.extras.update(device, scene, meshes, moves);
        self.cones.update(device, scene);
        evict
    }
}

/// A view's draw buffer of `capacity` slots and its bind group (one block bound at a time).
fn draw_buffer(
    device: &wgpu::Device,
    pipelines: &Pipelines,
    stride: u64,
    capacity: u64,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("viewer draws"),
        size: stride * capacity,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("viewer draws"),
        layout: &pipelines.draw_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buffer,
                offset: 0,
                size: wgpu::BufferSize::new(DRAW_BLOCK),
            }),
        }],
    });
    (buffer, group)
}

/// A solid as a view draws it, its mesh uploaded into the shared cache if it is new.
fn solid_item(device: &wgpu::Device, solid: &Solid, meshes: &mut HashMap<usize, MeshEntry>) -> SolidItem {
    let (shape, transform) = match &solid.mesh {
        Some(data) => {
            let key = solids::key(data);
            meshes.entry(key).or_insert_with(|| MeshEntry::new(device, data));
            (Shape::Mesh(key), solid.placement)
        }
        None => (Shape::Box, solid.placement * box_transform(solid.fallback)),
    };
    let finish = solid.finish;
    let alpha = (finish.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    SolidItem {
        shape,
        transform,
        colour: finish.colour.with_alpha(alpha),
        metallic: finish.metallic.clamp(0.0, 1.0),
        roughness: finish.roughness.clamp(0.0, 1.0),
        clearcoat: finish.clearcoat.clamp(0.0, 1.0),
        clearcoat_roughness: finish.clearcoat_roughness.clamp(0.0, 1.0),
        emission: finish.emission,
        transparent: alpha < 255,
        edges: solid.edges,
        own_colours: solid.own_colours,
        centre: solid.bounds().centre(),
        pick: solid.pick,
    }
}

/// The transform that turns the −1…1 cube into `bounds`.
fn box_transform(bounds: Aabb) -> Mat4 {
    let half = (bounds.size() * 0.5).max(Vec3::splat(1e-3));
    Mat4::from_translation(bounds.centre()) * Mat4::from_scale(half)
}
