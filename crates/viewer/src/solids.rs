//! Meshes on the GPU: each decoded model once (keyed by its `Arc<MeshData>`, shared between
//! views), and the unit cube boxes are drawn with.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use openspindle_mesh::{Decal, MeshData};
use wgpu::util::DeviceExt;

use crate::edges::EdgeBuffer;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    /// Its part's own colour in linear light, alpha 1; all 0 for none.
    colour: [f32; 4],
}

/// Triangles on the GPU.
pub(crate) struct GpuMesh {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuMesh {
    fn new(device: &wgpu::Device, label: &str, vertices: &[Vertex], indices: &[u32]) -> Self {
        let init = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        Self {
            vertices: init(bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX),
            indices: init(bytemuck::cast_slice(indices), wgpu::BufferUsages::INDEX),
            index_count: u32::try_from(indices.len()).unwrap_or(u32::MAX),
        }
    }

    /// The −1…1 cube, a face's four corners each with its normal.
    pub fn cube(device: &wgpu::Device) -> Self {
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for axis in 0..3 {
            for sign in [-1.0f32, 1.0] {
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                // Two axes across the face, ordered so its corners run counter-clockwise from
                // outside.
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let (u, v) = if sign > 0.0 { (u, v) } else { (v, u) };
                let base = u32::try_from(vertices.len()).unwrap_or(0);
                for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut position = [0.0; 3];
                    position[axis] = sign;
                    position[u] = a;
                    position[v] = b;
                    vertices.push(Vertex { position, normal, colour: [0.0; 4] });
                }
                indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        Self::new(device, "viewer cube", &vertices, &indices)
    }
}

/// A decal's vertex: where it is, its normal and where it is in the picture.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DecalVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

/// A model's decal on the GPU: its triangles, and its picture bound once it is uploaded
/// (`MeshEntry::upload_decals`, which needs the queue).
pub(crate) struct GpuDecal {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub index_count: u32,
    pub group: Option<wgpu::BindGroup>,
}

impl GpuDecal {
    fn new(device: &wgpu::Device, decal: &Decal) -> Self {
        let vertices: Vec<DecalVertex> = decal
            .positions
            .iter()
            .zip(&decal.normals)
            .zip(&decal.uvs)
            .map(|((&position, &normal), &uv)| DecalVertex { position, normal, uv })
            .collect();
        let init = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("viewer decal"),
                contents,
                usage,
            })
        };
        Self {
            vertices: init(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: init(bytemuck::cast_slice(&decal.indices), wgpu::BufferUsages::INDEX),
            index_count: u32::try_from(decal.indices.len()).unwrap_or(u32::MAX),
            group: None,
        }
    }
}

/// A decoded model on the GPU, with the `Arc` it came from (held, so its address, the cache's
/// key, is never reused while the entry lives).
pub(crate) struct MeshEntry {
    data: Arc<MeshData>,
    pub mesh: GpuMesh,
    pub edges: EdgeBuffer,
    /// Its decals, in the model's order.
    pub decals: Vec<GpuDecal>,
}

impl MeshEntry {
    pub fn new(device: &wgpu::Device, data: &Arc<MeshData>) -> Self {
        let mut vertices: Vec<Vertex> = data
            .positions
            .iter()
            .zip(&data.normals)
            .map(|(&position, &normal)| Vertex { position, normal, colour: [0.0; 4] })
            .collect();
        // Each part's vertices are its own: its colour on each of them.
        for part in &data.parts {
            let Some(colour) = part.colour else { continue };
            let [red, green, blue, _] = colour.to_linear_f32();
            let (first, count) = (part.first_index as usize, part.index_count as usize);
            for index in data.indices.iter().skip(first).take(count) {
                if let Some(vertex) = vertices.get_mut(*index as usize) {
                    vertex.colour = [red, green, blue, 1.0];
                }
            }
        }
        Self {
            data: data.clone(),
            mesh: GpuMesh::new(device, "viewer mesh", &vertices, &data.indices),
            edges: EdgeBuffer::of_mesh(device, data),
            decals: data.decals.iter().map(|decal| GpuDecal::new(device, decal)).collect(),
        }
    }

    /// Uploads the pictures of its decals not uploaded yet, each bound with `sampler` as
    /// `layout` (the decal pipeline's group 2) says.
    pub fn upload_decals(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) {
        for (gpu, decal) in
            self.decals.iter_mut().zip(&self.data.decals).filter(|(gpu, _)| gpu.group.is_none())
        {
            let image = &decal.image;
            let texture = device.create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("viewer decal picture"),
                    size: wgpu::Extent3d {
                        width: image.width,
                        height: image.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &image.rgba,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            gpu.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("viewer decal picture"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            }));
        }
    }
}

pub(crate) fn key(data: &Arc<MeshData>) -> usize {
    Arc::as_ptr(data) as usize
}
