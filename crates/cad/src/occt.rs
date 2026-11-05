//! The bridge to OpenCASCADE (src/occt.cpp): what one STEP file holds, as plain data. The one
//! module of the crate that is not safe Rust; cxx generates it, and the C++ side owns no
//! memory past the call.
#![allow(unsafe_code)]

#[cxx::bridge(namespace = "openspindle")]
pub(crate) mod ffi {
    /// A face: its surface (`kind`: 0 plane, 1 cylinder, 2 cone, 3 sphere, 4 torus, 5 other),
    /// placed by `location` and `axis`; `radius` (a torus's major radius), `minor` (a torus's
    /// minor radius), `angle` (a cone's half angle, radians); `normal` out of the material at a
    /// point of it; `material_outside` for a cylinder whose material is outside it (a hole).
    struct FaceInfo {
        kind: u8,
        location: [f64; 3],
        axis: [f64; 3],
        radius: f64,
        minor: f64,
        angle: f64,
        normal: [f64; 3],
        material_outside: bool,
        area: f64,
        centroid: [f64; 3],
        solid: u32,
        edges: Vec<u32>,
    }

    /// An edge: its curve (`kind`: 0 line, 1 circle, 2 other), a circle's `location`, `axis` and
    /// `radius`; its vertices and the faces it bounds, by index.
    struct EdgeInfo {
        kind: u8,
        location: [f64; 3],
        axis: [f64; 3],
        radius: f64,
        first: u32,
        last: u32,
        faces: Vec<u32>,
    }

    /// One part (an XCAF simple shape), in its own frame: its name, faces, edges, vertices (x,
    /// y, z each) and mesh, the face of each mesh vertex, each face's colour (linear r, g, b; r
    /// below 0 for none), and each edge as a polyline (`edge_points`, x, y, z each; edge `i`'s
    /// points end before point `edge_ends[i]`).
    struct Component {
        name: String,
        faces: Vec<FaceInfo>,
        edges: Vec<EdgeInfo>,
        vertices: Vec<f64>,
        edge_points: Vec<f64>,
        edge_ends: Vec<u32>,
        positions: Vec<f64>,
        normals: Vec<f64>,
        indices: Vec<u32>,
        vertex_faces: Vec<u32>,
        face_colors: Vec<f32>,
    }

    /// One occurrence of the assembly tree: its name, its parent (-1 for a root), the part it
    /// is of (-1 for an assembly) and its frame in its parent's (a 3x4 matrix, row by row).
    struct TreeNode {
        name: String,
        parent: i32,
        component: i32,
        transform: [f64; 12],
    }

    struct StepRead {
        components: Vec<Component>,
        nodes: Vec<TreeNode>,
    }

    unsafe extern "C++" {
        include!("openspindle-cad/include/occt.h");

        fn read_step(bytes: &[u8], deflection: f64, angle: f64) -> Result<StepRead>;
    }
}
