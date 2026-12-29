//! Binary glTF, the one module for it: writing a mesh as a self-contained GLB, checking
//! that a chosen GLB is one, counting what it draws, measuring its box, reading the appearance it
//! carries, and the asset a model of it is (`asset_of`). Decoding a mesh to draw is the scene's.

use openspindle_domain::models::model::{
    BoundingBox, MAX_BODIES, MODEL_LIMITS, ModelAppearance, ModelAsset, ModelMesh,
};
use openspindle_domain::primitives::normalize_text;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::json::{JsonObject, stringify};
use crate::schema::read_value;

/// One indexed triangle mesh in millimetres, Z up: STEP's convention and the bed's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshArrays {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub indices: Vec<u32>,
}

/// `MeshArrays`, or the same layout in plain numbers such as OCCT's doubles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshInput {
    pub positions: Vec<f64>,
    pub normals: Vec<f64>,
    pub indices: Vec<u32>,
    /// The face each vertex is of (the index of a face of the model's `Geometry`), written as
    /// the `_FACE` attribute; empty for a mesh without faces (a GLB Fusion sent).
    pub faces: Vec<u32>,
}

impl From<&MeshArrays> for MeshInput {
    fn from(mesh: &MeshArrays) -> Self {
        Self {
            positions: mesh.positions.iter().map(|value| f64::from(*value)).collect(),
            normals: mesh.normals.iter().map(|value| f64::from(*value)).collect(),
            indices: mesh.indices.clone(),
            faces: Vec::new(),
        }
    }
}

/// How a GLB names and describes its mesh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GlbOptions {
    /// Names the node, mesh and material.
    pub name: String,
    /// The tool that wrote the file (`asset.generator`).
    pub generator: String,
    /// Base colour, linear RGB from 0 to 1.
    pub color: Option<[f64; 3]>,
    /// Provenance kept in `asset.extras`, such as the source file.
    pub extras: Option<JsonObject>,
}

/// A part's glTF metallic-roughness material; the colour is linear RGB from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlbMaterial {
    pub color: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
}

/// One part of a model: its mesh and the material it is drawn in, named by `name`.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbPart {
    pub name: String,
    pub mesh: MeshInput,
    pub material: GlbMaterial,
}

const MIB: usize = 1024 * 1024;
const GLB_MAGIC: u32 = 0x4654_6c67;
const JSON_CHUNK: u32 = 0x4e4f_534a;
const BIN_CHUNK: u32 = 0x004e_4942;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
/// A primitive drawn as a line list.
const LINES: u32 = 1;
/// Aluminium grey, for parts without a colour of their own.
const DEFAULT_COLOR: [f64; 3] = [0.72, 0.74, 0.77];
/// Each part's metal and roughness when a mesh has one colour.
const SINGLE_METALLIC: f64 = 0.65;
const SINGLE_ROUGHNESS: f64 = 0.38;

/// glTF is metres, Y up: a −90° rotation about X maps (x, y, z) to (x, z, −y). Doubles are
/// scaled before they round to float, so the bed conversion's OCCT output rounds once.
fn to_gltf_axes(values: &[f64], scale: f64) -> Vec<f32> {
    let mut converted = vec![0.0f32; values.len()];
    for (point, out) in values.chunks(3).zip(converted.chunks_mut(3)) {
        let at = |index: usize| point.get(index).copied().unwrap_or(f64::NAN);
        let coordinates = [at(0) * scale, at(2) * scale, -at(1) * scale];
        for (slot, value) in out.iter_mut().zip(coordinates) {
            *slot = value as f32;
        }
    }
    converted
}

/// The smallest and largest coordinate along each axis, as JSON numbers.
fn bounds(positions: &[f32]) -> (Vec<Value>, Vec<Value>) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for (index, value) in positions.iter().enumerate() {
        let axis = index % 3;
        let value = f64::from(*value);
        min[axis] = if value.is_nan() || min[axis].is_nan() { f64::NAN } else { min[axis].min(value) };
        max[axis] = if value.is_nan() || max[axis].is_nan() { f64::NAN } else { max[axis].max(value) };
    }
    (
        min.iter().map(|value| Value::from(*value)).collect(),
        max.iter().map(|value| Value::from(*value)).collect(),
    )
}

/// One mesh as a self-contained binary glTF 2.0 file, which `glbInBedSpace` returns to bed
/// space. The layout matches the GLBs in public/models.
pub fn write_glb(mesh: &MeshInput, options: &GlbOptions) -> Result<Vec<u8>, String> {
    write_glb_decals(mesh, &[], options)
}

/// `write_glb` with `decals` over its mesh (`write_glb_with_decals`).
pub fn write_glb_decals(
    mesh: &MeshInput,
    decals: &[GlbDecal],
    options: &GlbOptions,
) -> Result<Vec<u8>, String> {
    write_glb_bodies(std::slice::from_ref(mesh), decals, options)
}

/// `write_glb_decals` with a primitive per body of `bodies`, each in the one material a mesh of
/// `write_glb` is drawn in, so that what reads it tells the bodies apart (`measure_bodies`). One
/// body is laid out as `write_glb_decals` lays out its mesh.
pub fn write_glb_bodies(
    bodies: &[MeshInput],
    decals: &[GlbDecal],
    options: &GlbOptions,
) -> Result<Vec<u8>, String> {
    let material = GlbMaterial {
        color: options.color.unwrap_or(DEFAULT_COLOR),
        metallic: SINGLE_METALLIC,
        roughness: SINGLE_ROUGHNESS,
    };
    let parts: Vec<GlbPart> = bodies
        .iter()
        .map(|mesh| GlbPart { name: options.name.clone(), mesh: mesh.clone(), material })
        .collect();
    write_glb_with_decals(&parts, decals, options)
}

/// Parts in materials of their own as one self-contained binary glTF 2.0 file: one node and
/// mesh named `options.name`, with a primitive per part. A single part is laid out as
/// `write_glb` always wrote it. `options.color` is not read.
pub fn write_glb_parts(parts: &[GlbPart], options: &GlbOptions) -> Result<Vec<u8>, String> {
    write_glb_with_decals(parts, &[], options)
}

/// A picture on some of a model's faces (Fusion's decal): their triangles, each vertex where it
/// is in the picture, and the picture's file.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbDecal {
    pub name: String,
    /// Its faces' triangles, as a part's.
    pub mesh: MeshInput,
    /// Two per vertex: 0…1 across the picture from its left, 0…1 down from its top.
    pub uvs: Vec<f64>,
    /// "image/png" or "image/jpeg".
    pub mime_type: String,
    pub image: Vec<u8>,
    /// How see-through it is drawn: 0 not at all, 1 fully.
    pub opacity: f64,
}

/// A decal's material: matte, its picture's colour, blended over what is behind it.
const DECAL_ROUGHNESS: f64 = 0.6;
/// glTF's linear filter and clamp-to-edge wrap.
const LINEAR: u32 = 9729;
const CLAMP_TO_EDGE: u32 = 33071;

/// Some of a body's triangles, all in one colour: linear RGB from 0 to 1, None for the model's
/// (`GlbOptions::color`).
#[derive(Debug, Clone, PartialEq)]
pub struct GlbRun {
    pub mesh: MeshInput,
    pub color: Option<[f64; 3]>,
    /// The body they are of: runs of one body are measured as one (`measure_bodies`).
    pub body: usize,
}

/// `write_glb_bodies` for bodies whose faces have colours of their own: a primitive per run, each
/// marked with its body (`extras.body`), in one material per colour, as metal and rough as a
/// mesh of `write_glb` is.
pub fn write_glb_runs(runs: &[GlbRun], decals: &[GlbDecal], options: &GlbOptions) -> Result<Vec<u8>, String> {
    let parts: Vec<GlbPart> = runs
        .iter()
        .map(|run| GlbPart {
            name: options.name.clone(),
            mesh: run.mesh.clone(),
            material: GlbMaterial {
                color: run.color.or(options.color).unwrap_or(DEFAULT_COLOR),
                metallic: SINGLE_METALLIC,
                roughness: SINGLE_ROUGHNESS,
            },
        })
        .collect();
    let bodies: Vec<usize> = runs.iter().map(|run| run.body).collect();
    write_glb_file(&parts, Some(&bodies), decals, &[], options)
}

/// `write_glb_runs` for a model with exact geometry (a STEP file's), with `edges` each of its
/// geometry's edges as a polyline (by the edge's index, mm, Z up): one line list after the
/// runs, each vertex naming its edge (`_EDGE`, as `_FACE` names a face), which the view draws
/// and picks edges by.
pub fn write_glb_edged(
    runs: &[GlbRun],
    edges: &[Vec<[f64; 3]>],
    options: &GlbOptions,
) -> Result<Vec<u8>, String> {
    let parts: Vec<GlbPart> = runs
        .iter()
        .map(|run| GlbPart {
            name: options.name.clone(),
            mesh: run.mesh.clone(),
            material: GlbMaterial {
                color: run.color.or(options.color).unwrap_or(DEFAULT_COLOR),
                metallic: SINGLE_METALLIC,
                roughness: SINGLE_ROUGHNESS,
            },
        })
        .collect();
    let bodies: Vec<usize> = runs.iter().map(|run| run.body).collect();
    write_glb_file(&parts, Some(&bodies), &[], edges, options)
}

/// `write_glb_parts`, then `decals` as primitives of their own after the parts: each with
/// texture coordinates and a blended material whose base colour texture is its picture,
/// embedded in the binary chunk.
pub fn write_glb_with_decals(
    parts: &[GlbPart],
    decals: &[GlbDecal],
    options: &GlbOptions,
) -> Result<Vec<u8>, String> {
    write_glb_file(parts, None, decals, &[], options)
}

/// `write_glb_with_decals`, with `bodies` each part's body: its primitive marked with it, and
/// one material for the parts of one; and `edges` as one line list (`write_glb_edged`).
fn write_glb_file(
    parts: &[GlbPart],
    bodies: Option<&[usize]>,
    decals: &[GlbDecal],
    edges: &[Vec<[f64; 3]>],
    options: &GlbOptions,
) -> Result<Vec<u8>, String> {
    if parts.is_empty() {
        return Err("A GLB needs at least one part.".to_owned());
    }
    let triangles = |mesh: &MeshInput| {
        !mesh.indices.is_empty()
            && mesh.indices.len().is_multiple_of(3)
            && mesh.positions.len().is_multiple_of(3)
            && mesh.normals.len() == mesh.positions.len()
            && (mesh.faces.is_empty() || mesh.faces.len() * 3 == mesh.positions.len())
    };
    if !parts.iter().all(|part| triangles(&part.mesh)) || !decals.iter().all(|decal| triangles(&decal.mesh)) {
        return Err("A GLB mesh needs triangles and a normal per vertex.".to_owned());
    }
    if decals.iter().any(|decal| {
        decal.uvs.len() != decal.mesh.positions.len() / 3 * 2
            || !matches!(decal.mime_type.as_str(), "image/png" | "image/jpeg")
            || decal.image.is_empty()
    }) {
        return Err("A GLB decal needs a picture (PNG or JPEG) and a point in it per vertex.".to_owned());
    }
    // Each array in the binary chunk, with its buffer target (None for a picture), 4-byte
    // aligned: its views, then its accessors, then its primitives.
    let mut views: Vec<(Vec<u8>, Option<u32>)> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let floats = |values: &[f32]| values.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<u8>>();
    let push = |views: &mut Vec<(Vec<u8>, Option<u32>)>, bytes: Vec<u8>, target: Option<u32>| {
        views.push((bytes, target));
        views.len() - 1
    };
    let geometry = |views: &mut Vec<(Vec<u8>, Option<u32>)>, accessors: &mut Vec<Value>, mesh: &MeshInput| {
        let positions = to_gltf_axes(&mesh.positions, 0.001);
        let normals = to_gltf_axes(&mesh.normals, 1.0);
        let (min, max) = bounds(&positions);
        let view = push(views, floats(&positions), Some(ARRAY_BUFFER));
        accessors.push(json!({
            "bufferView": view, "componentType": FLOAT, "count": positions.len() / 3, "type": "VEC3",
            "min": min, "max": max,
        }));
        let view = push(views, floats(&normals), Some(ARRAY_BUFFER));
        accessors.push(
            json!({ "bufferView": view, "componentType": FLOAT, "count": normals.len() / 3, "type": "VEC3" }),
        );
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|value| value.to_le_bytes()).collect();
        let view = push(views, indices, Some(ELEMENT_ARRAY_BUFFER));
        accessors.push(json!({ "bufferView": view, "componentType": UNSIGNED_INT, "count": mesh.indices.len(), "type": "SCALAR" }));
        let first = accessors.len() - 3;
        // Faces as floats: glTF allows unsigned ints for indices alone, and a float holds every
        // face index below `FACE_LIMIT` exactly.
        let faces = (!mesh.faces.is_empty()).then(|| {
            let faces: Vec<f32> = mesh.faces.iter().map(|face| *face as f32).collect();
            let view = push(views, floats(&faces), Some(ARRAY_BUFFER));
            accessors.push(
                json!({ "bufferView": view, "componentType": FLOAT, "count": faces.len(), "type": "SCALAR" }),
            );
            accessors.len() - 1
        });
        (first, faces)
    };
    let mut primitives = Vec::with_capacity(parts.len() + decals.len());
    let mut materials = Vec::with_capacity(parts.len() + decals.len());
    // With bodies, the material each one written stands for.
    let mut written: Vec<GlbMaterial> = Vec::new();
    for (index, GlbPart { name, mesh, material }) in parts.iter().enumerate() {
        let (first, faces) = geometry(&mut views, &mut accessors, mesh);
        let body = bodies.and_then(|bodies| bodies.get(index));
        let shared = body.and_then(|_| written.iter().position(|held| held == material));
        let mut attributes = json!({ "POSITION": first, "NORMAL": first + 1 });
        if let (Some(faces), Some(map)) = (faces, attributes.as_object_mut()) {
            map.insert("_FACE".into(), json!(faces));
        }
        let mut primitive = json!({
            "attributes": attributes,
            "indices": first + 2,
            "material": shared.unwrap_or(materials.len()),
        });
        if let (Some(body), Some(map)) = (body, primitive.as_object_mut()) {
            map.insert("extras".into(), json!({ "body": body }));
        }
        primitives.push(primitive);
        if shared.is_some() {
            continue;
        }
        written.push(*material);
        let [red, green, blue] = material.color;
        materials.push(json!({
            "name": name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [red, green, blue, 1],
                "metallicFactor": material.metallic,
                "roughnessFactor": material.roughness,
            },
            "doubleSided": false,
        }));
    }
    let mut images = Vec::with_capacity(decals.len());
    let mut textures = Vec::with_capacity(decals.len());
    for (index, decal) in decals.iter().enumerate() {
        let (first, _) = geometry(&mut views, &mut accessors, &decal.mesh);
        let uvs: Vec<f32> = decal.uvs.iter().map(|value| *value as f32).collect();
        let view = push(&mut views, floats(&uvs), Some(ARRAY_BUFFER));
        accessors.push(
            json!({ "bufferView": view, "componentType": FLOAT, "count": uvs.len() / 2, "type": "VEC2" }),
        );
        let uv = accessors.len() - 1;
        let picture = push(&mut views, decal.image.clone(), None);
        images.push(json!({ "bufferView": picture, "mimeType": decal.mime_type }));
        textures.push(json!({ "source": index, "sampler": 0 }));
        primitives.push(json!({
            "attributes": { "POSITION": first, "NORMAL": first + 1, "TEXCOORD_0": uv },
            "indices": first + 2,
            "material": materials.len(),
            "extras": { "decal": true },
        }));
        materials.push(json!({
            "name": decal.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [1, 1, 1, decal.opacity.clamp(0.0, 1.0)],
                "baseColorTexture": { "index": index },
                "metallicFactor": 0,
                "roughnessFactor": DECAL_ROUGHNESS,
            },
            "alphaMode": "BLEND",
            "doubleSided": false,
        }));
    }
    if edges.iter().any(|line| line.len() > 1) {
        let mut points: Vec<f64> = Vec::new();
        let mut of: Vec<f32> = Vec::new();
        let mut pairs: Vec<u32> = Vec::new();
        for (edge, line) in edges.iter().enumerate() {
            let start = (points.len() / 3) as u32;
            for point in line {
                points.extend_from_slice(point);
                of.push(edge as f32);
            }
            for next in 1..line.len() as u32 {
                pairs.extend([start + next - 1, start + next]);
            }
        }
        let positions = to_gltf_axes(&points, 0.001);
        let (min, max) = bounds(&positions);
        let view = push(&mut views, floats(&positions), Some(ARRAY_BUFFER));
        accessors.push(json!({
            "bufferView": view, "componentType": FLOAT, "count": positions.len() / 3, "type": "VEC3",
            "min": min, "max": max,
        }));
        let view = push(&mut views, floats(&of), Some(ARRAY_BUFFER));
        accessors
            .push(json!({ "bufferView": view, "componentType": FLOAT, "count": of.len(), "type": "SCALAR" }));
        let indices: Vec<u8> = pairs.iter().flat_map(|value| value.to_le_bytes()).collect();
        let view = push(&mut views, indices, Some(ELEMENT_ARRAY_BUFFER));
        accessors.push(json!({ "bufferView": view, "componentType": UNSIGNED_INT, "count": pairs.len(), "type": "SCALAR" }));
        let first = accessors.len() - 3;
        primitives.push(json!({
            "attributes": { "POSITION": first, "_EDGE": first + 1 },
            "indices": first + 2,
            "mode": LINES,
        }));
    }
    let mut offsets = Vec::with_capacity(views.len());
    let mut binary_length = 0usize;
    for (bytes, _) in &views {
        offsets.push(binary_length);
        binary_length += bytes.len().div_ceil(4) * 4;
    }
    let mut asset = JsonObject::new();
    asset.insert("version".into(), json!("2.0"));
    asset.insert("generator".into(), json!(options.generator));
    if let Some(extras) = &options.extras {
        asset.insert("extras".into(), Value::Object(extras.clone()));
    }
    let buffer_views: Vec<Value> = views
        .iter()
        .enumerate()
        .map(|(view, (bytes, target))| {
            let mut entry = json!({ "buffer": 0, "byteOffset": offsets[view], "byteLength": bytes.len() });
            if let (Some(target), Some(map)) = (target, entry.as_object_mut()) {
                map.insert("target".into(), json!(target));
            }
            entry
        })
        .collect();
    let mut document = json!({
        "asset": Value::Object(asset),
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": options.name, "mesh": 0 }],
        "meshes": [{ "name": options.name, "primitives": primitives }],
        "materials": materials,
        "buffers": [{ "byteLength": binary_length }],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    if let (false, Some(map)) = (decals.is_empty(), document.as_object_mut()) {
        map.insert("images".into(), Value::Array(images));
        map.insert("textures".into(), Value::Array(textures));
        map.insert(
            "samplers".into(),
            json!([{ "magFilter": LINEAR, "minFilter": LINEAR, "wrapS": CLAMP_TO_EDGE, "wrapT": CLAMP_TO_EDGE }]),
        );
    }
    let json = stringify(&document).into_bytes();
    // Chunks are 4-byte aligned: JSON pads with spaces, binary data with zeros.
    let json_length = json.len().div_ceil(4) * 4;
    let binary_start = 20 + json_length + 8;
    let total = binary_start + binary_length;
    let word = |value: usize| u32::try_from(value).map_err(|_| "The GLB is too large.".to_owned());
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&word(total)?.to_le_bytes());
    glb.extend_from_slice(&word(json_length)?.to_le_bytes());
    glb.extend_from_slice(&JSON_CHUNK.to_le_bytes());
    glb.extend_from_slice(&json);
    glb.resize(20 + json_length, 0x20);
    glb.extend_from_slice(&word(binary_length)?.to_le_bytes());
    glb.extend_from_slice(&BIN_CHUNK.to_le_bytes());
    for (bytes, _) in &views {
        glb.extend_from_slice(bytes);
        glb.resize(glb.len().div_ceil(4) * 4, 0);
    }
    Ok(glb)
}

/// A little-endian 32-bit word of `bytes` at `offset`; 0 past the end.
fn word_at(bytes: &[u8], offset: usize) -> u32 {
    match bytes.get(offset..offset + 4) {
        Some(&[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
        _ => 0,
    }
}

/// `new TextDecoder().decode(bytes)`: UTF-8 with replacement characters, without a leading
/// byte order mark.
fn decode_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
}

/// Fails on metadata that names a resource URI, or nests or holds too much to inspect.
fn inspect(value: &Value, depth: usize, nodes: &mut usize) -> Result<(), String> {
    *nodes += 1;
    if *nodes > 100_000 || depth > 32 {
        return Err("The model metadata is too complex.".to_owned());
    }
    match value {
        Value::Object(map) => {
            for (key, child) in crate::json::ordered_entries(map) {
                if key == "uri" {
                    return Err("GLB models must embed all geometry and textures.".to_owned());
                }
                inspect(child, depth + 1, nodes)?;
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(|item| inspect(item, depth + 1, nodes)),
        _ => Ok(()),
    }
}

/// A model must be one self-contained GLB; never load resource URIs from its metadata.
pub fn validate_glb(bytes: &[u8], max_bytes: usize) -> Result<(), String> {
    if bytes.len() > max_bytes {
        return Err(format!(
            "Models must be {} MB or smaller.",
            openspindle_nc::numbers::number_text(max_bytes as f64 / MIB as f64)
        ));
    }
    if bytes.len() < 20
        || word_at(bytes, 0) != GLB_MAGIC
        || word_at(bytes, 4) != 2
        || word_at(bytes, 8) as usize != bytes.len()
    {
        return Err("Choose a valid binary glTF (.glb) model.".to_owned());
    }
    let mut offset = 12usize;
    let mut chunks = 0;
    let mut document: Option<Value> = None;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err("The model file is incomplete.".to_owned());
        }
        let length = word_at(bytes, offset) as usize;
        let kind = word_at(bytes, offset + 4);
        offset += 8;
        let expected = if chunks == 0 { JSON_CHUNK } else { BIN_CHUNK };
        if !length.is_multiple_of(4) || offset + length > bytes.len() || chunks > 1 || kind != expected {
            return Err("The model has invalid GLB chunks.".to_owned());
        }
        if chunks == 0 {
            let text = decode_text(&bytes[offset..offset + length]);
            document = Some(
                serde_json::from_str(&text).map_err(|_| "The model has invalid glTF metadata.".to_owned())?,
            );
        }
        offset += length;
        chunks += 1;
    }
    // A GLB without a JSON chunk inspects `undefined`, which passes.
    if let Some(document) = &document {
        inspect(document, 0, &mut 0)?;
    }
    let version =
        document.as_ref().and_then(|document| document.get("asset")).and_then(|asset| asset.get("version"));
    if !matches!(version, Some(Value::String(version)) if version == "2.0") {
        return Err("Only glTF 2.0 models are supported.".to_owned());
    }
    Ok(())
}

/// Triangles and vertices of a GLB's meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GlbStats {
    pub triangles: u64,
    pub vertices: u64,
}

#[derive(Deserialize)]
struct Accessor {
    count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: Option<u64>,
}

#[derive(Deserialize)]
struct Primitive {
    attributes: Attributes,
    indices: Option<u64>,
    mode: Option<i64>,
}

#[derive(Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}

/// The parts of a glTF document that size its meshes.
#[derive(Deserialize)]
struct MeshCounts {
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    meshes: Vec<Mesh>,
}

/// Triangles and vertices of a GLB that passed `validate_glb`, counting each mesh once.
pub fn glb_stats(bytes: &[u8]) -> Result<GlbStats, String> {
    const INVALID: &str = "The model has invalid glTF metadata.";
    let end = (20 + word_at(bytes, 12) as usize).min(bytes.len());
    let json = bytes.get(20.min(end)..end).unwrap_or_default();
    let value: Value = serde_json::from_str(&decode_text(json)).map_err(|_| INVALID.to_owned())?;
    let counts: MeshCounts = read_value(&value).map_err(|_| INVALID.to_owned())?;
    let count = |accessor: Option<u64>| {
        accessor
            .and_then(|accessor| counts.accessors.get(usize::try_from(accessor).ok()?))
            .map(|found| found.count)
            .ok_or_else(|| INVALID.to_owned())
    };
    let mut stats = GlbStats::default();
    for mesh in &counts.meshes {
        for primitive in &mesh.primitives {
            // Only triangle lists (mode 4, the default) are drawn as surfaces.
            if primitive.mode.unwrap_or(4) != 4 {
                continue;
            }
            let positions = count(primitive.attributes.position)?;
            let corners = match primitive.indices {
                None => positions,
                indices => count(indices)?,
            };
            stats.triangles += corners / 3;
            stats.vertices += positions;
        }
    }
    Ok(stats)
}

// ---------------------------------------------------------------------------------------------
// Measuring: the box of every drawn vertex, node transforms applied, in the bed's
// space (glTF's metres with Y up turned into millimetres with Z up, as the viewer draws models),
// to the micrometre.

/// Setup and machine coordinates are bounded to ±10 m.
const COORDINATE_LIMIT: f64 = 10_000.0;

type Mat4 = [f64; 16];

/// Column-major `a × b`.
fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            out[column * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[column * 4 + k]).sum();
        }
    }
    out
}

fn transform(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn numbers<const N: usize>(value: Option<&Value>) -> Option<[f64; N]> {
    let list = value?.as_array()?;
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(list) {
        *slot = item.as_f64()?;
    }
    (list.len() == N).then_some(out)
}

/// A node's local matrix: its `matrix`, else translation × rotation × scale.
fn local(node: &Value) -> Mat4 {
    if let Some(matrix) = numbers::<16>(node.get("matrix")) {
        return matrix;
    }
    let [tx, ty, tz] = numbers::<3>(node.get("translation")).unwrap_or([0.0; 3]);
    let [x, y, z, w] = numbers::<4>(node.get("rotation")).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let [sx, sy, sz] = numbers::<3>(node.get("scale")).unwrap_or([1.0; 3]);
    let rotation = [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y + z * w),
        2.0 * (x * z - y * w),
        0.0,
        2.0 * (x * y - z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z + x * w),
        0.0,
        2.0 * (x * z + y * w),
        2.0 * (y * z - x * w),
        1.0 - 2.0 * (x * x + y * y),
        0.0,
        tx,
        ty,
        tz,
        1.0,
    ];
    let scale = [sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, sz, 0.0, 0.0, 0.0, 0.0, 1.0];
    multiply(&rotation, &scale)
}

/// The GLB's JSON document and binary chunk.
fn chunks(bytes: &[u8]) -> Option<(Value, &[u8])> {
    let json_length = word_at(bytes, 12) as usize;
    let json: Value = serde_json::from_str(&decode_text(bytes.get(20..20 + json_length)?)).ok()?;
    let bin_start = 20 + json_length;
    let blob = match bytes.get(bin_start..bin_start + 4) {
        Some(_) => {
            let length = word_at(bytes, bin_start) as usize;
            bytes.get(bin_start + 8..bin_start + 8 + length)?
        }
        None => &[],
    };
    Some((json, blob))
}

/// The positions of accessor `index`: read from the binary chunk when they are plain floats,
/// else the corners of the accessor's min and max.
fn positions(json: &Value, blob: &[u8], index: usize) -> Option<Vec<[f64; 3]>> {
    let accessor = json.get("accessors")?.get(index)?;
    let count = accessor.get("count")?.as_u64()? as usize;
    let float = accessor.get("componentType")?.as_u64()? == u64::from(FLOAT);
    let view = accessor
        .get("bufferView")
        .and_then(Value::as_u64)
        .and_then(|v| json.get("bufferViews")?.get(v as usize));
    if let (true, Some(view), None) = (float, view, accessor.get("sparse")) {
        let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
            + accessor.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = view.get("byteStride").and_then(Value::as_u64).map_or(12, |stride| stride as usize);
        let read = |at: usize| -> Option<f64> {
            match blob.get(at..at + 4)? {
                &[a, b, c, d] => Some(f64::from(f32::from_le_bytes([a, b, c, d]))),
                _ => None,
            }
        };
        return (0..count)
            .map(|i| {
                let at = start + i * stride;
                Some([read(at)?, read(at + 4)?, read(at + 8)?])
            })
            .collect();
    }
    let (min, max) = (numbers::<3>(accessor.get("min"))?, numbers::<3>(accessor.get("max"))?);
    Some(
        (0..8)
            .map(|corner| {
                let pick = |axis: usize| if corner >> axis & 1 == 0 { min[axis] } else { max[axis] };
                [pick(0), pick(1), pick(2)]
            })
            .collect(),
    )
}

/// Each node that draws a mesh, with its matrix into the bed's space (glTF's metres, Y up, a
/// quarter turn about X and × 1000), its parents' transforms applied: the default scene's nodes
/// and their children. None for a cycle or a node the file does not have.
fn mesh_nodes(json: &Value) -> Option<Vec<(Mat4, usize)>> {
    let scene = json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = json
        .get("scenes")?
        .get(scene)?
        .get("nodes")?
        .as_array()?
        .iter()
        .filter_map(|node| node.as_u64().map(|node| node as usize))
        .collect();
    let bed = [1000.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1000.0, 0.0, 0.0, -1000.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let mut found = Vec::new();
    let mut stack: Vec<(usize, Mat4, usize)> = roots.into_iter().map(|node| (node, bed, 0)).collect();
    while let Some((index, parent, depth)) = stack.pop() {
        // A cycle is not glTF: stop at a depth no real model reaches.
        if depth > 64 {
            return None;
        }
        let node = json.get("nodes")?.get(index)?;
        let world = multiply(&parent, &local(node));
        if let Some(mesh) = node.get("mesh").and_then(Value::as_u64) {
            found.push((world, mesh as usize));
        }
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            stack.extend(
                children
                    .iter()
                    .filter_map(|child| child.as_u64())
                    .map(|child| (child as usize, world, depth + 1)),
            );
        }
    }
    Some(found)
}

/// A GLB's box in millimetres, Z up (glTF's metres, Y up, a quarter turn about X and × 1000, as
/// the viewer draws models), of every drawn vertex with its nodes' transforms, to the
/// micrometre: the model's own frame. A decal this writes (`is_written_decal`) lies on the
/// model's faces and is no part of its box. None when it draws nothing finite within ±10 m.
pub fn measure(bytes: &[u8]) -> Option<BoundingBox> {
    let (json, blob) = chunks(bytes)?;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for (world, mesh) in mesh_nodes(&json)? {
        let primitives = json.get("meshes")?.get(mesh)?.get("primitives")?.as_array()?;
        for primitive in primitives.iter().filter(|primitive| !is_written_decal(primitive)) {
            let Some(position) =
                primitive.get("attributes").and_then(|a| a.get("POSITION")).and_then(Value::as_u64)
            else {
                continue;
            };
            for point in positions(&json, blob, position as usize)? {
                let p = transform(&world, point);
                for axis in 0..3 {
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
            }
        }
    }
    let (min, max) = (min.map(micrometre), max.map(micrometre));
    let finite = min.iter().chain(&max).all(|value| value.is_finite() && value.abs() <= COORDINATE_LIMIT);
    (finite && min.iter().zip(&max).all(|(a, b)| a <= b)).then_some(BoundingBox { min, max })
}

/// To the micrometre, without a negative zero.
fn micrometre(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0 + 0.0
}

// ---------------------------------------------------------------------------------------------
// Bodies: the boxes a model's pieces fill, in the frame `measure` measures it in, so that what
// collides with a model is its pieces rather than its box (a vise's plate and jaws, not one box
// up to the jaws' tops over the whole plate).

/// The most connected pieces one primitive is split into before touching ones are joined: past
/// it, the primitive is one piece.
const MAX_PIECES: usize = 256;
/// How near two pieces' boxes are to touch, and the grid vertices are joined on, mm.
const TOUCHING: f64 = 0.001;

/// A box as its least and greatest corner.
type Corners = ([f64; 3], [f64; 3]);

/// The boxes of a GLB's bodies, millimetres, Z up, in its own frame (`measure`'s), to the
/// micrometre: each connected piece of each drawn triangle primitive (a Autodesk Fusion part's GLB has
/// one per body, or the primitives marked as one body's together), its vertices joined where
/// they meet; the pieces of a primitive whose boxes
/// touch made one, and boxes inside another left out. A decal (a primitive with a base colour
/// texture) is no body. Empty for a model of one body (its box is `measure`'s), of more than
/// `MAX_BODIES`, or that cannot be read so.
pub fn measure_bodies(bytes: &[u8]) -> Vec<BoundingBox> {
    let Some(boxes) = body_boxes(bytes) else { return Vec::new() };
    let kept: Vec<BoundingBox> = boxes
        .iter()
        .enumerate()
        // Of two boxes the same, the first is kept.
        .filter(|(index, held)| {
            !boxes.iter().enumerate().any(|(other, outer)| {
                other != *index && inside(held, outer) && (!inside(outer, held) || other < *index)
            })
        })
        .map(|(_, (min, max))| BoundingBox { min: min.map(micrometre), max: max.map(micrometre) })
        .collect();
    let finite = kept.iter().all(|body| {
        body.min.iter().chain(&body.max).all(|value| value.is_finite() && value.abs() <= COORDINATE_LIMIT)
    });
    match finite && (2..=MAX_BODIES).contains(&kept.len()) {
        true => kept,
        false => Vec::new(),
    }
}

/// The points and triangles of a node's primitives marked as one body (`write_glb_runs`), and
/// whether they all could be read as triangles.
struct BodyGroup {
    node: usize,
    body: u64,
    points: Vec<[f64; 3]>,
    triangles: Vec<u32>,
    whole: bool,
}

/// Every primitive's pieces' boxes, the primitives marked as one body's measured together; None
/// when the file cannot be read so, or has too many.
fn body_boxes(bytes: &[u8]) -> Option<Vec<Corners>> {
    let (json, blob) = chunks(bytes)?;
    let mut boxes = Vec::new();
    let mut groups: Vec<BodyGroup> = Vec::new();
    for (node, (world, mesh)) in mesh_nodes(&json)?.into_iter().enumerate() {
        let primitives = json.get("meshes")?.get(mesh)?.get("primitives")?.as_array()?;
        for primitive in primitives {
            // Only triangle lists (mode 4, the default) are surfaces, and a decal lies on them.
            if primitive.get("mode").and_then(Value::as_u64).unwrap_or(4) != 4 || is_decal(&json, primitive) {
                continue;
            }
            let Some(position) =
                primitive.get("attributes").and_then(|a| a.get("POSITION")).and_then(Value::as_u64)
            else {
                continue;
            };
            let position = position as usize;
            let count = json.get("accessors")?.get(position)?.get("count")?.as_u64()? as usize;
            let points: Vec<[f64; 3]> =
                positions(&json, blob, position)?.into_iter().map(|point| transform(&world, point)).collect();
            // Positions that are not plain floats are only their accessor's box.
            let triangles = match (points.len() == count, primitive.get("indices").and_then(Value::as_u64)) {
                (false, _) => None,
                (true, Some(indices)) => indices_of(&json, blob, indices as usize),
                (true, None) => Some((0..count as u32).collect()),
            };
            if let Some(body) = primitive.pointer("/extras/body").and_then(Value::as_u64) {
                let index = match groups.iter().position(|group| group.node == node && group.body == body) {
                    Some(index) => index,
                    None => {
                        groups.push(BodyGroup {
                            node,
                            body,
                            points: Vec::new(),
                            triangles: Vec::new(),
                            whole: true,
                        });
                        groups.len() - 1
                    }
                };
                let group = groups.get_mut(index)?;
                let base = u32::try_from(group.points.len()).ok()?;
                match triangles {
                    Some(triangles) => group.triangles.extend(triangles.iter().map(|index| index + base)),
                    None => group.whole = false,
                }
                group.points.extend(points);
                continue;
            }
            match triangles.and_then(|triangles| pieces(&points, &triangles)) {
                Some(found) => boxes.extend(found),
                None => boxes.extend(corners_of(points.iter().copied())),
            }
            if boxes.len() > MAX_PIECES * 4 {
                return None;
            }
        }
    }
    for group in groups {
        let found = match group.whole {
            true => pieces(&group.points, &group.triangles),
            false => None,
        };
        match found {
            Some(found) => boxes.extend(found),
            None => boxes.extend(corners_of(group.points.iter().copied())),
        }
        if boxes.len() > MAX_PIECES * 4 {
            return None;
        }
    }
    Some(boxes)
}

/// A decal as `write_glb_file` writes one: its primitive marked so.
fn is_written_decal(primitive: &Value) -> bool {
    primitive.pointer("/extras/decal").and_then(Value::as_bool) == Some(true)
}

/// A primitive's material has a base colour texture: it is a decal over the model's faces.
fn is_decal(json: &Value, primitive: &Value) -> bool {
    let Some(material) = primitive.get("material").and_then(Value::as_u64) else { return false };
    json.get("materials")
        .and_then(|materials| materials.get(material as usize))
        .and_then(|material| material.get("pbrMetallicRoughness"))
        .and_then(|pbr| pbr.get("baseColorTexture"))
        .is_some()
}

/// The indices of accessor `index`: unsigned bytes, shorts or ints in the binary chunk; None for
/// another kind, a sparse accessor or one past the chunk.
fn indices_of(json: &Value, blob: &[u8], index: usize) -> Option<Vec<u32>> {
    let accessor = json.get("accessors")?.get(index)?;
    if accessor.get("sparse").is_some() {
        return None;
    }
    let count = accessor.get("count")?.as_u64()? as usize;
    let size = match accessor.get("componentType")?.as_u64()? {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        _ => return None,
    };
    let view = json.get("bufferViews")?.get(accessor.get("bufferView")?.as_u64()? as usize)?;
    let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + accessor.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let stride = view.get("byteStride").and_then(Value::as_u64).map_or(size, |stride| stride as usize);
    (0..count)
        .map(|i| match *blob.get(start + i * stride..start + i * stride + size)? {
            [a] => Some(u32::from(a)),
            [a, b] => Some(u32::from(u16::from_le_bytes([a, b]))),
            [a, b, c, d] => Some(u32::from_le_bytes([a, b, c, d])),
            _ => None,
        })
        .collect()
}

/// The box of `points`; None for none.
fn corners_of(points: impl Iterator<Item = [f64; 3]>) -> Option<Corners> {
    points.fold(None, |held: Option<Corners>, point| {
        let (min, max) = held.unwrap_or((point, point));
        Some((
            [0, 1, 2].map(|axis| min[axis].min(point[axis])),
            [0, 1, 2].map(|axis| max[axis].max(point[axis])),
        ))
    })
}

/// `inner` lies in `outer`, to `TOUCHING`.
fn inside(inner: &Corners, outer: &Corners) -> bool {
    (0..3).all(|axis| inner.0[axis] >= outer.0[axis] - TOUCHING && inner.1[axis] <= outer.1[axis] + TOUCHING)
}

/// Two boxes overlap or touch, to `TOUCHING`.
fn touching(a: &Corners, b: &Corners) -> bool {
    (0..3).all(|axis| a.0[axis] <= b.1[axis] + TOUCHING && b.0[axis] <= a.1[axis] + TOUCHING)
}

/// The boxes of the connected pieces of the triangles `indices` over `points` (vertices at the
/// same place, to `TOUCHING`, are one), pieces whose boxes touch made one; None for an index past
/// the points, or more than `MAX_PIECES` pieces.
fn pieces(points: &[[f64; 3]], indices: &[u32]) -> Option<Vec<Corners>> {
    let mut places: std::collections::HashMap<[i64; 3], usize> = std::collections::HashMap::new();
    let joined: Vec<usize> = points
        .iter()
        .map(|point| {
            let key = point.map(|value| (value / TOUCHING).round() as i64);
            let next = places.len();
            *places.entry(key).or_insert(next)
        })
        .collect();
    let mut parent: Vec<usize> = (0..places.len()).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while let Some(&up) = parent.get(at) {
            if up == at {
                break;
            }
            let grand = parent.get(up).copied().unwrap_or(up);
            if let Some(slot) = parent.get_mut(at) {
                *slot = grand;
            }
            at = up;
        }
        at
    }
    let mut used = vec![false; places.len()];
    for triangle in indices.as_chunks::<3>().0 {
        let mut corners = [0usize; 3];
        for (slot, index) in corners.iter_mut().zip(triangle) {
            *slot = *joined.get(*index as usize)?;
            if let Some(flag) = used.get_mut(*slot) {
                *flag = true;
            }
        }
        let [a, b, c] = corners.map(|corner| root(&mut parent, corner));
        for other in [b, c] {
            let (a, other) = (root(&mut parent, a), root(&mut parent, other));
            if let Some(slot) = parent.get_mut(other) {
                *slot = a;
            }
        }
    }
    let mut boxes: std::collections::HashMap<usize, Corners> = std::collections::HashMap::new();
    for (point, place) in points.iter().zip(&joined) {
        if !used.get(*place).copied().unwrap_or(false) {
            continue;
        }
        let piece = root(&mut parent, *place);
        let held = boxes.entry(piece).or_insert((*point, *point));
        *held = (
            [0, 1, 2].map(|axis| held.0[axis].min(point[axis])),
            [0, 1, 2].map(|axis| held.1[axis].max(point[axis])),
        );
        if boxes.len() > MAX_PIECES {
            return None;
        }
    }
    let mut boxes: Vec<Corners> = boxes.into_values().collect();
    // Pieces whose boxes touch are one: joined until none do.
    let mut index = 0;
    while index < boxes.len() {
        let mut grown = false;
        let mut other = index + 1;
        while other < boxes.len() {
            match (boxes.get(index), boxes.get(other)) {
                (Some(held), Some(next)) if touching(held, next) => {
                    let joined = corners_of([held.0, held.1, next.0, next.1].into_iter())?;
                    boxes.swap_remove(other);
                    if let Some(slot) = boxes.get_mut(index) {
                        *slot = joined;
                    }
                    grown = true;
                }
                _ => other += 1,
            }
        }
        // A grown box may touch one it was checked against before.
        if !grown {
            index += 1;
        }
    }
    Some(boxes)
}

/// The appearance a GLB carries (`asset.extras.appearance.color`, "#rrggbb", as OpenSpindle
/// writes a Autodesk Fusion model), read from its JSON chunk alone; None without one.
pub fn appearance(bytes: &[u8]) -> Option<ModelAppearance> {
    if word_at(bytes, 0) != GLB_MAGIC || word_at(bytes, 16) != JSON_CHUNK {
        return None;
    }
    let length = word_at(bytes, 12) as usize;
    let json: Value =
        serde_json::from_str(&decode_text(bytes.get(20..20usize.checked_add(length)?)?)).ok()?;
    let color = json.pointer("/asset/extras/appearance/color")?.as_str()?;
    let appearance = ModelAppearance { color: color.to_ascii_lowercase() };
    appearance.validate().is_ok().then_some(appearance)
}

/// The SHA-256 of bytes in lower-case hex: a model's id is its mesh's.
pub fn model_id(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// "1,000,000".
fn grouped(value: i64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The asset a GLB is as a model (`importModel`): small enough, a valid self-contained GLB with
/// surfaces, not too many triangles, finite within 10 m; its id the SHA-256 of its bytes as they
/// are (never rewritten), its box measured, its appearance lifted out, named `name` ("Model"
/// without one), added at `added_at` (ms since the epoch), without a source file. Else why not.
pub fn asset_of(name: &str, bytes: &[u8], added_at: i64) -> Result<ModelAsset, String> {
    if bytes.len() as i64 > MODEL_LIMITS.source_bytes {
        return Err(format!("Model files must be {} MB or smaller.", MODEL_LIMITS.source_bytes / MIB as i64));
    }
    validate_glb(bytes, MODEL_LIMITS.mesh_bytes as usize)?;
    let triangles = glb_stats(bytes)?.triangles as i64;
    if triangles == 0 {
        return Err("The model contains no surfaces to show.".to_owned());
    }
    if triangles > MODEL_LIMITS.triangles {
        return Err(format!(
            "The model has more than {} triangles. Simplify it and try again.",
            grouped(MODEL_LIMITS.triangles)
        ));
    }
    let bounds = measure(bytes)
        .ok_or_else(|| "The model must contain finite geometry within 10 metres of its origin.".to_owned())?;
    let name = match normalize_text(name) {
        name if name.is_empty() => "Model".to_owned(),
        name => name,
    };
    Ok(ModelAsset {
        id: model_id(bytes),
        name,
        source: None,
        mesh: ModelMesh { bytes: bytes.len() as i64, triangles },
        bounding_box: bounds,
        added_at,
        appearance: appearance(bytes),
        collision_boxes: measure_bodies(bytes),
        geometry: None,
    })
}
