//! The solids' edges as the edge shader takes them (edges.wgsl): a mesh's creases and open
//! edges, drawn always, and its smooth edges with their two faces' normals, drawn where they are
//! on the outline; the cube's edges with their faces' normals, drawn where a face of theirs is
//! towards the eye (so a see-through box shows its front edges only).

use bytemuck::{Pod, Zeroable};
use openspindle_mesh::MeshData;
use wgpu::util::DeviceExt;

/// One edge, as the edge shader's instance attributes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EdgeInstance {
    start: [f32; 3],
    end: [f32; 3],
    /// Its two faces' normals (unused for an edge drawn always).
    normals: [[f32; 3]; 2],
    kind: u32,
}

/// When an edge is drawn (edges.wgsl's kinds).
#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    Always = 0,
    /// Where one of its faces is towards the eye.
    Front = 1,
    /// Where it is on the outline: one face towards the eye, the other away.
    Outline = 2,
}

impl EdgeInstance {
    fn new(ends: [[f32; 3]; 2], normals: [[f32; 3]; 2], kind: Kind) -> Self {
        Self { start: ends[0], end: ends[1], normals, kind: kind as u32 }
    }
}

/// Edges on the GPU, uploaded once.
pub(crate) struct EdgeBuffer {
    pub buffer: Option<wgpu::Buffer>,
    pub count: u32,
}

impl EdgeBuffer {
    fn new(device: &wgpu::Device, label: &str, edges: &[EdgeInstance]) -> Self {
        if edges.is_empty() {
            return Self { buffer: None, count: 0 };
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(edges),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self { buffer: Some(buffer), count: u32::try_from(edges.len()).unwrap_or(u32::MAX) }
    }

    /// A decoded model's edges.
    pub fn of_mesh(device: &wgpu::Device, data: &MeshData) -> Self {
        let creases = data.creases.iter().map(|&ends| EdgeInstance::new(ends, [[0.0; 3]; 2], Kind::Always));
        let smooth = data.smooth_edges.iter().map(|e| EdgeInstance::new(e.ends, e.normals, Kind::Outline));
        let edges: Vec<EdgeInstance> = creases.chain(smooth).collect();
        Self::new(device, "viewer edges", &edges)
    }

    /// The −1…1 cube's twelve edges.
    pub fn cube(device: &wgpu::Device) -> Self {
        let mut edges = Vec::with_capacity(12);
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut start = [0.0f32; 3];
                start[axis] = -1.0;
                start[u] = a;
                start[v] = b;
                let mut end = start;
                end[axis] = 1.0;
                // The two faces it joins.
                let (mut face_u, mut face_v) = ([0.0f32; 3], [0.0f32; 3]);
                face_u[u] = a;
                face_v[v] = b;
                edges.push(EdgeInstance::new([start, end], [face_u, face_v], Kind::Front));
            }
        }
        Self::new(device, "viewer cube edges", &edges)
    }
}
