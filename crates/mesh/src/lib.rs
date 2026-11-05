//! A model's mesh on the CPU: its triangles, edges and box in millimetres, decoded from a glTF
//! binary, and the colours it carries.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod aabb;
mod colour;
mod glb;

pub use aabb::Aabb;
pub use colour::Rgba;
pub use glb::{
    CREASE_ANGLE, Decal, DecalImage, MeshData, MeshEdge, MeshError, MeshPart, SmoothEdge, decode_glb,
};
