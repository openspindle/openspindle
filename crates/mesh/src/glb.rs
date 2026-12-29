//! Decoding a glTF binary model into one mesh in scene units, on the CPU (meant for a worker
//! thread: the paint callback never parses anything).

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec3};
use gltf::accessor::{DataType, Dimensions};
use gltf::mesh::Mode;

use crate::aabb::Aabb;
use crate::colour::Rgba;

/// Faces meeting at more than this, in degrees, have their edge drawn in the edges style.
pub const CREASE_ANGLE: f32 = 30.0;

/// Positions closer than this, millimetres, count as one vertex when finding creases.
const WELD: f32 = 1e-3;

/// The widest and tallest a decal's picture may be, pixels.
const DECAL_PIXELS: u32 = 4096;
/// The most decals one model draws.
const MAX_DECALS: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum MeshError {
    #[error("the model could not be read: {0}")]
    Read(String),
    #[error("the model has no triangles")]
    Empty,
    /// The model needs what the reader does not do (compressed or quantised geometry, data
    /// outside the file); its box stands in for it.
    #[error("the model uses {0}, which is not read; its box stands in for it")]
    Unsupported(String),
}

/// A model's triangles in its own frame, millimetres with Z up, every glTF node's transform
/// baked in.
#[derive(Clone, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    /// Unit length, one per position.
    pub normals: Vec<[f32; 3]>,
    /// Three per triangle, counter-clockwise from outside.
    pub indices: Vec<u32>,
    pub bounds: Aabb,
    /// The edges where faces crease by more than [`CREASE_ANGLE`], and the open edges.
    pub creases: Vec<[[f32; 3]; 2]>,
    /// The other edges between two faces, which are drawn where they are on the outline.
    pub smooth_edges: Vec<SmoothEdge>,
    /// Pictures on its faces (Fusion's decals), drawn over them; not part of its triangles,
    /// edges or box.
    pub decals: Vec<Decal>,
    /// Its triangles in the colours of their primitives' materials, in index order, each part's
    /// vertices its own; empty for a model in one colour.
    pub parts: Vec<MeshPart>,
    /// The face of the model's exact geometry each triangle is of (its GLB's `_FACE`), in index
    /// order; empty for a mesh without faces.
    pub faces: Vec<u32>,
    /// The edges of the model's exact geometry as polylines (its GLB's line list, each vertex's
    /// `_EDGE`); empty for a mesh without them. Where there are any, they are its creases.
    pub edges: Vec<MeshEdge>,
}

/// A side of a face's outline, and the triangle of the face it bounds.
pub type FaceSide = ([[f32; 3]; 2], [[f32; 3]; 3]);

impl MeshData {
    /// The outline of face `face` of the model's exact geometry, as its triangles draw it: the
    /// sides of its triangles no other of its triangles shares (by their ends' positions, bit for
    /// bit), each with its triangle (which way it faces is the side's). Empty for a face it has no
    /// triangles of.
    pub fn face_outline(&self, face: u32) -> Vec<FaceSide> {
        type Ends = ([u32; 3], [u32; 3]);
        let key = |p: [f32; 3]| p.map(f32::to_bits);
        let corner = |k: u32| self.positions.get(k as usize).copied();
        let mut sides: HashMap<Ends, (FaceSide, u32)> = HashMap::new();
        let triangles =
            self.indices.as_chunks::<3>().0.iter().zip(&self.faces).filter(|(_, of)| **of == face);
        for (triangle, _) in triangles {
            let (Some(ta), Some(tb), Some(tc)) =
                (corner(triangle[0]), corner(triangle[1]), corner(triangle[2]))
            else {
                continue;
            };
            for (a, b) in [(triangle[0], triangle[1]), (triangle[1], triangle[2]), (triangle[2], triangle[0])]
            {
                let (Some(&pa), Some(&pb)) = (self.positions.get(a as usize), self.positions.get(b as usize))
                else {
                    continue;
                };
                let (ka, kb) = (key(pa), key(pb));
                let id = if ka <= kb { (ka, kb) } else { (kb, ka) };
                sides.entry(id).or_insert((([pa, pb], [ta, tb, tc]), 0)).1 += 1;
            }
        }
        sides.into_values().filter(|(_, count)| *count == 1).map(|(side, _)| side).collect()
    }

    /// The line of edge `edge` of the model's exact geometry, as its mesh draws it (`edges`), a
    /// pair of points a piece. Empty for an edge it does not draw.
    pub fn edge_lines(&self, edge: u32) -> Vec<[[f32; 3]; 2]> {
        let lines = self.edges.iter().filter(|line| line.edge == edge);
        lines.flat_map(|line| line.points.windows(2).map(|pair| [pair[0], pair[1]])).collect()
    }

    /// A point of edge `edge` as its mesh draws it, half way along its points: away from its ends.
    pub fn edge_middle(&self, edge: u32) -> Option<[f32; 3]> {
        let line = self.edges.iter().find(|line| line.edge == edge)?;
        line.points.get(line.points.len() / 2).copied()
    }
}

/// An edge of a model's exact geometry, as its mesh draws it: the edge's index and its points.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshEdge {
    pub edge: u32,
    pub points: Vec<[f32; 3]>,
}

/// A run of a model's triangles in one colour: `index_count` of its indices from `first_index`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPart {
    pub first_index: u32,
    pub index_count: u32,
    /// Its material's base colour; None for a primitive without a material.
    pub colour: Option<Rgba>,
}

/// A picture on some of a model's faces: their triangles (in the model's frame, as its own),
/// each vertex where it is in the picture.
#[derive(Clone)]
pub struct Decal {
    pub positions: Vec<[f32; 3]>,
    /// Unit length, one per position.
    pub normals: Vec<[f32; 3]>,
    /// Where each position is in the picture: 0…1 across from its left, 0…1 down from its top.
    pub uvs: Vec<[f32; 2]>,
    /// Three per triangle.
    pub indices: Vec<u32>,
    pub image: Arc<DecalImage>,
}

/// A decal's picture: sRGB, straight alpha, its opacity applied, row by row from the top.
#[derive(Clone, PartialEq, Eq)]
pub struct DecalImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// An edge between two faces meeting at less than [`CREASE_ANGLE`]: drawn only where it is on
/// the outline, one of its faces towards the eye and the other away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothEdge {
    pub ends: [[f32; 3]; 2],
    /// Its two faces' normals.
    pub normals: [[f32; 3]; 2],
}

impl std::fmt::Debug for MeshData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeshData")
            .field("vertices", &self.positions.len())
            .field("triangles", &(self.indices.len() / 3))
            .field("creases", &self.creases.len())
            .field("smooth_edges", &self.smooth_edges.len())
            .field("decals", &self.decals.len())
            .field("edges", &self.edges.len())
            .field("parts", &self.parts.len())
            .field("bounds", &self.bounds)
            .finish()
    }
}

/// Extensions that change how geometry is stored, which the reader does not decode.
const UNSUPPORTED_EXTENSIONS: [(&str, &str); 3] = [
    ("KHR_draco_mesh_compression", "Draco-compressed geometry"),
    ("EXT_meshopt_compression", "meshopt-compressed geometry"),
    ("KHR_mesh_quantization", "quantised geometry"),
];

/// Reads a self-contained GLB into one mesh: the triangles of its default scene (else its first),
/// every node's transform applied. glTF is metres with Y up; the result is millimetres with Z up
/// (turned +90° about X, scaled ×1000). Each primitive's material's base colour is kept in its
/// part (`MeshData::parts`, none when they all have one colour), but for materials with a base
/// colour texture: their primitives are its decals, the picture over its faces (a picture that
/// cannot be read leaves its decal out).
pub fn decode_glb(bytes: &[u8]) -> Result<MeshData, MeshError> {
    let gltf::Gltf { document, blob } =
        gltf::Gltf::from_slice(bytes).map_err(|e| MeshError::Read(e.to_string()))?;
    for used in document.extensions_used().chain(document.extensions_required()) {
        if let Some((_, what)) = UNSUPPORTED_EXTENSIONS.iter().find(|(name, _)| *name == used) {
            return Err(MeshError::Unsupported((*what).to_string()));
        }
    }
    // Only the GLB's own binary chunk: no files or data URLs beside it.
    let blob = blob.unwrap_or_default();
    for buffer in document.buffers() {
        match buffer.source() {
            gltf::buffer::Source::Bin if blob.len() >= buffer.length() => {}
            gltf::buffer::Source::Bin => {
                return Err(MeshError::Read("its binary chunk is too short".into()));
            }
            gltf::buffer::Source::Uri(_) => {
                return Err(MeshError::Unsupported("data outside the file".into()));
            }
        }
    }
    let data = |buffer: gltf::Buffer<'_>| match buffer.source() {
        gltf::buffer::Source::Bin => Some(blob.as_slice()),
        gltf::buffer::Source::Uri(_) => None,
    };

    let Some(scene) = document.default_scene().or_else(|| document.scenes().next()) else {
        return Err(MeshError::Empty);
    };
    let wrap = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) * Mat4::from_scale(Vec3::splat(1000.0));
    let mut out = MeshData::default();
    // Depth-first, each node with its parents' transforms. glTF nodes form a forest, but a
    // malformed file could loop: no deeper than the node count.
    let mut stack: Vec<(gltf::Node<'_>, Mat4, usize)> = scene.nodes().map(|n| (n, wrap, 0)).collect();
    let limit = document.nodes().len();
    while let Some((node, parent, depth)) = stack.pop() {
        if depth > limit {
            return Err(MeshError::Read("its nodes form a loop".into()));
        }
        let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        if let Some(mesh) = node.mesh() {
            for primitive in mesh.primitives() {
                if primitive.mode() == Mode::Lines {
                    append_edges(&mut out, &primitive, transform, &data);
                    continue;
                }
                if primitive.mode() != Mode::Triangles {
                    continue;
                }
                match primitive.material().pbr_metallic_roughness().base_color_texture() {
                    Some(texture) if out.decals.len() < MAX_DECALS => {
                        let opacity = primitive.material().pbr_metallic_roughness().base_color_factor()[3];
                        if let Some(decal) = decal(&primitive, transform, &texture, opacity, &data)? {
                            out.decals.push(decal);
                        }
                    }
                    Some(_) => {}
                    None => {
                        let first = out.indices.len();
                        append(&mut out, &primitive, transform, &data)?;
                        let material = primitive.material();
                        let colour = material.index().map(|_| {
                            Rgba::from_linear_f32(material.pbr_metallic_roughness().base_color_factor())
                        });
                        let (Ok(first_index), Ok(index_count)) =
                            (u32::try_from(first), u32::try_from(out.indices.len() - first))
                        else {
                            return Err(MeshError::Read("too many vertices".into()));
                        };
                        if index_count > 0 {
                            out.parts.push(MeshPart { first_index, index_count, colour });
                        }
                    }
                }
            }
        }
        stack.extend(node.children().map(|child| (child, transform, depth + 1)));
    }
    if out.indices.is_empty() {
        return Err(MeshError::Empty);
    }
    // Faces name the whole mesh's triangles, or none of them.
    if out.faces.len() * 3 != out.indices.len() {
        out.faces.clear();
    }
    // A model in one colour is drawn as one.
    if out.parts.windows(2).all(|pair| pair[0].colour == pair[1].colour) {
        out.parts.clear();
    }
    out.bounds = Aabb::of_points(out.positions.iter().map(|p| Vec3::from_array(*p))).unwrap_or_default();
    (out.creases, out.smooth_edges) = edges(&out.positions, &out.indices, CREASE_ANGLE);
    // A model's exact edges are its creases, as a CAD program draws them.
    if !out.edges.is_empty() {
        out.creases =
            out.edges.iter().flat_map(|edge| edge.points.windows(2).map(|pair| [pair[0], pair[1]])).collect();
    }
    Ok(out)
}

/// Adds a line list's edges (`_EDGE`, floats that hold whole numbers: each vertex's edge, an
/// edge's points one after another), moved by `transform`, to `out`; a line list without
/// `_EDGE` adds nothing.
fn append_edges<'s, F>(out: &mut MeshData, primitive: &gltf::Primitive<'_>, transform: Mat4, data: &F)
where
    F: Clone + for<'b> Fn(gltf::Buffer<'b>) -> Option<&'s [u8]>,
{
    let reader = primitive.reader(data.clone());
    let Some(positions) = reader.read_positions() else { return };
    let positions: Vec<[f32; 3]> =
        positions.map(|p| transform.transform_point3(Vec3::from_array(p)).to_array()).collect();
    let Some(of) = primitive
        .get(&gltf::Semantic::Extras("EDGE".to_owned()))
        .filter(|of| of.data_type() == DataType::F32 && of.dimensions() == Dimensions::Scalar)
        .and_then(|of| gltf::accessor::Iter::<f32>::new(of, data.clone()))
        .map(Iterator::collect::<Vec<f32>>)
        .filter(|of| of.len() == positions.len())
    else {
        return;
    };
    for (point, edge) in positions.into_iter().zip(of) {
        let edge = edge as u32;
        match out.edges.last_mut() {
            Some(last) if last.edge == edge => last.points.push(point),
            _ => out.edges.push(MeshEdge { edge, points: vec![point] }),
        }
    }
}

/// Adds one triangle primitive, moved by `transform`, to `out`.
fn append<'s, F>(
    out: &mut MeshData,
    primitive: &gltf::Primitive<'_>,
    transform: Mat4,
    data: &F,
) -> Result<(), MeshError>
where
    F: Clone + for<'b> Fn(gltf::Buffer<'b>) -> Option<&'s [u8]>,
{
    let float_vec3 = |semantic: gltf::Semantic| {
        primitive
            .get(&semantic)
            .is_none_or(|a| a.data_type() == DataType::F32 && a.dimensions() == Dimensions::Vec3)
    };
    if !float_vec3(gltf::Semantic::Positions) || !float_vec3(gltf::Semantic::Normals) {
        return Err(MeshError::Unsupported("quantised geometry".into()));
    }
    let reader = primitive.reader(data.clone());
    let Some(positions) = reader.read_positions() else { return Ok(()) };
    let positions: Vec<Vec3> = positions.map(Vec3::from_array).collect();
    let count = positions.len();
    let indices: Vec<u32> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None => (0..u32::try_from(count).map_err(|_| MeshError::Read("too many vertices".into()))?).collect(),
    };
    if indices.iter().any(|&i| i as usize >= count) {
        return Err(MeshError::Read("an index is out of range".into()));
    }
    let normals: Vec<Vec3> = match reader.read_normals() {
        Some(normals) => normals.map(Vec3::from_array).collect(),
        None => Vec::new(),
    };
    let normals = if normals.len() == count { normals } else { vertex_normals(&positions, &indices) };

    let base = u32::try_from(out.positions.len()).map_err(|_| MeshError::Read("too many vertices".into()))?;
    let normal_matrix = Mat3::from_mat4(transform).inverse().transpose();
    let mirrored = transform.determinant() < 0.0;
    out.positions.extend(positions.iter().map(|&p| transform.transform_point3(p).to_array()));
    out.normals.extend(normals.iter().map(|&n| (normal_matrix * n).normalize_or(Vec3::Z).to_array()));
    // Each vertex's face (`_FACE`, floats that hold whole numbers): a triangle is its first
    // vertex's.
    let faces: Option<Vec<f32>> = primitive
        .get(&gltf::Semantic::Extras("FACE".to_owned()))
        .filter(|faces| faces.data_type() == DataType::F32 && faces.dimensions() == Dimensions::Scalar)
        .and_then(|faces| gltf::accessor::Iter::<f32>::new(faces, data.clone()))
        .map(Iterator::collect)
        .filter(|faces: &Vec<f32>| faces.len() == count);
    for tri in indices.as_chunks::<3>().0 {
        if let Some(faces) = &faces {
            out.faces.push(faces[tri[0] as usize] as u32);
        }
        let [a, b, c] = tri.map(|i| i + base);
        out.indices.extend(if mirrored { [a, c, b] } else { [a, b, c] });
    }
    Ok(())
}

/// A decal's primitive, moved by `transform`, with its picture (`texture`'s, `opacity` applied);
/// None without texture coordinates or a picture that can be read.
fn decal<'s, F>(
    primitive: &gltf::Primitive<'_>,
    transform: Mat4,
    texture: &gltf::texture::Info<'_>,
    opacity: f32,
    data: &F,
) -> Result<Option<Decal>, MeshError>
where
    F: Clone + for<'b> Fn(gltf::Buffer<'b>) -> Option<&'s [u8]>,
{
    let mut mesh = MeshData::default();
    append(&mut mesh, primitive, transform, data)?;
    let reader = primitive.reader(data.clone());
    let Some(uvs) = reader.read_tex_coords(texture.tex_coord()) else { return Ok(None) };
    let uvs: Vec<[f32; 2]> = uvs.into_f32().collect();
    if uvs.len() != mesh.positions.len() || mesh.indices.is_empty() {
        return Ok(None);
    }
    let gltf::image::Source::View { view, mime_type } = texture.texture().source().source() else {
        return Ok(None);
    };
    let Some(bytes) =
        data(view.buffer()).and_then(|blob| blob.get(view.offset()..view.offset() + view.length()))
    else {
        return Ok(None);
    };
    let format = match mime_type {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        _ => return Ok(None),
    };
    let Ok(picture) = image::load_from_memory_with_format(bytes, format) else { return Ok(None) };
    if picture.width() == 0 || picture.height() == 0 || picture.width().max(picture.height()) > DECAL_PIXELS {
        return Ok(None);
    }
    let mut rgba = picture.into_rgba8();
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity < 1.0 {
        for pixel in rgba.pixels_mut() {
            pixel.0[3] = (f32::from(pixel.0[3]) * opacity).round() as u8;
        }
    }
    let image = DecalImage { width: rgba.width(), height: rgba.height(), rgba: Arc::from(rgba.into_raw()) };
    Ok(Some(Decal {
        positions: mesh.positions,
        normals: mesh.normals,
        uvs,
        indices: mesh.indices,
        image: Arc::new(image),
    }))
}

/// Smooth normals for a primitive that has none: each vertex's faces' normals, weighted by area.
fn vertex_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| i as usize);
        let face = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for i in [a, b, c] {
            normals[i] += face;
        }
    }
    normals.into_iter().map(|n| n.normalize_or(Vec3::Z)).collect()
}

/// An edge seen once so far: its face's normal and its ends.
type OpenEdge = (Vec3, [f32; 3], [f32; 3]);

/// The edges where two faces meet at more than `angle` degrees and the edges of one face only,
/// then the other edges between two faces: vertices welded by
/// position, then one pass over the edges.
fn edges(positions: &[[f32; 3]], indices: &[u32], angle: f32) -> (Vec<[[f32; 3]; 2]>, Vec<SmoothEdge>) {
    let threshold = angle.to_radians().cos();
    let quantise = |p: &[f32; 3]| p.map(|v| (v / WELD).round() as i64);
    let mut welded: HashMap<[i64; 3], u32> = HashMap::with_capacity(positions.len());
    let ids: Vec<u32> = positions
        .iter()
        .map(|p| {
            let next = u32::try_from(welded.len()).unwrap_or(u32::MAX);
            *welded.entry(quantise(p)).or_insert(next)
        })
        .collect();

    let mut open: HashMap<(u32, u32), OpenEdge> = HashMap::with_capacity(indices.len());
    let mut out = Vec::new();
    let mut smooth = Vec::new();
    for tri in indices.as_chunks::<3>().0 {
        let v = tri.map(|i| i as usize);
        let w = v.map(|i| ids[i]);
        if w[0] == w[1] || w[1] == w[2] || w[0] == w[2] {
            continue;
        }
        let p = v.map(|i| Vec3::from_array(positions[i]));
        let Some(normal) = (p[1] - p[0]).cross(p[2] - p[0]).try_normalize() else { continue };
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let key = (w[i].min(w[j]), w[i].max(w[j]));
            match open.remove(&key) {
                Some((other, a, b)) => {
                    if normal.dot(other) <= threshold {
                        out.push([a, b]);
                    } else {
                        smooth.push(SmoothEdge {
                            ends: [a, b],
                            normals: [other.to_array(), normal.to_array()],
                        });
                    }
                }
                None => {
                    open.insert(key, (normal, positions[v[i]], positions[v[j]]));
                }
            }
        }
    }
    out.extend(open.into_values().map(|(_, a, b)| [a, b]));
    (out, smooth)
}
