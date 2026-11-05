//! Reading STEP files (ISO 10303-21, AP203, AP214 and AP242) with OpenCASCADE's XCAF reader, once,
//! when a model is added: the file's assembly tree, and each part once, as its exact geometry
//! (faces, edges and vertices, `Geometry`) and a mesh to draw, in runs of one colour, whose
//! vertices name the face they are of. Millimetres, as the file has them in its own axes; a file
//! in other units is converted.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod occt;

use std::collections::HashMap;

use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::models::geometry::{Curve, Edge, Face, FeatureOfSize, Geometry, Surface};

use occt::ffi;

/// The most a triangle strays from the face it stands for, mm.
pub const MESH_DEFLECTION: f64 = 0.05;

/// The most two neighbouring triangles of a curved face turn from each other, radians.
pub const MESH_ANGLE: f64 = 0.5;

/// Triangles of one part in one colour.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    /// Their colour as the file paints their faces, linear RGB from 0 to 1; None for none.
    pub color: Option<[f64; 3]>,
    pub positions: Vec<f64>,
    pub normals: Vec<f64>,
    pub indices: Vec<u32>,
    /// The face each vertex is of: its index in the part's `Geometry::faces`.
    pub faces: Vec<u32>,
}

/// One part of a STEP file (an XCAF simple shape), in its own frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub geometry: Geometry,
    pub runs: Vec<Run>,
    /// Each of its geometry's edges as a polyline to draw and pick, by the edge's index: the
    /// mesh's own points along it (empty for a degenerate edge).
    pub edge_lines: Vec<Vec<[f64; 3]>>,
}

/// One occurrence of a STEP file's assembly tree: a part, or an assembly of the occurrences
/// whose `parent` it is.
#[derive(Debug, Clone, PartialEq)]
pub struct StepOccurrence {
    pub name: String,
    /// Its parent occurrence, by index; None for a root.
    pub parent: Option<usize>,
    /// The part it is of, by index; None for an assembly.
    pub part: Option<usize>,
    /// Its frame in its parent's (the file's, for a root).
    pub frame: Frame3,
}

/// What a STEP file holds: its parts, and the tree of their occurrences, parents before children.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepModel {
    pub parts: Vec<Part>,
    pub occurrences: Vec<StepOccurrence>,
}

fn unit(vector: [f64; 3]) -> [f64; 3] {
    let length = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    match length > 0.0 {
        true => vector.map(|value| value / length),
        false => vector,
    }
}

fn surface(face: &ffi::FaceInfo) -> Surface {
    let (location, axis) = (face.location, unit(face.axis));
    match face.kind {
        0 => Surface::Plane { location, normal: unit(face.normal) },
        1 => {
            let feature = match face.material_outside {
                true => FeatureOfSize::Internal,
                false => FeatureOfSize::External,
            };
            Surface::CylindricalSurface { location, axis, radius: face.radius, feature }
        }
        2 => Surface::ConicalSurface { location, axis, radius: face.radius, semi_angle: face.angle },
        3 => Surface::SphericalSurface { location, radius: face.radius },
        4 => Surface::ToroidalSurface { location, axis, major_radius: face.radius, minor_radius: face.minor },
        _ => Surface::Freeform,
    }
}

fn curve(edge: &ffi::EdgeInfo) -> Curve {
    match edge.kind {
        0 => Curve::Line,
        1 => Curve::Circle { location: edge.location, axis: unit(edge.axis), radius: edge.radius },
        _ => Curve::Freeform,
    }
}

/// The parts' mesh in runs of one colour, each vertex taken once.
fn runs(component: &ffi::Component) -> Result<Vec<Run>, String> {
    let vertices = component.positions.len() / 3;
    let broken = component.normals.len() != component.positions.len()
        || component.vertex_faces.len() != vertices
        || component.indices.iter().any(|vertex| *vertex as usize >= vertices);
    if broken {
        return Err("The STEP file's mesh does not hold together.".to_owned());
    }
    let color = |face: u32| {
        let at = face as usize * 3;
        let rgb = component.face_colors.get(at..at + 3)?;
        (rgb[0] >= 0.0).then(|| [rgb[0], rgb[1], rgb[2]].map(f64::from))
    };
    let mut runs: Vec<Run> = Vec::new();
    let mut run_of: HashMap<Option<[u64; 3]>, usize> = HashMap::new();
    let mut taken: Vec<HashMap<u32, u32>> = Vec::new();
    let (triangles, _) = component.indices.as_chunks::<3>();
    for triangle in triangles {
        let face = component.vertex_faces[triangle[0] as usize];
        let color = color(face);
        let at = *run_of.entry(color.map(|rgb| rgb.map(f64::to_bits))).or_insert_with(|| {
            runs.push(Run { color, ..Run::default() });
            taken.push(HashMap::new());
            runs.len() - 1
        });
        let (run, taken) = (&mut runs[at], &mut taken[at]);
        for &vertex in triangle {
            let next = (run.positions.len() / 3) as u32;
            let slot = *taken.entry(vertex).or_insert_with(|| {
                let from = vertex as usize * 3;
                run.positions.extend_from_slice(&component.positions[from..from + 3]);
                run.normals.extend_from_slice(&component.normals[from..from + 3]);
                run.faces.push(component.vertex_faces[vertex as usize]);
                next
            });
            run.indices.push(slot);
        }
    }
    Ok(runs)
}

fn part(component: &ffi::Component) -> Result<Part, String> {
    let faces = component
        .faces
        .iter()
        .map(|face| Face {
            solid: face.solid,
            surface: surface(face),
            area: face.area,
            centroid: face.centroid,
            edges: face.edges.clone(),
        })
        .collect();
    let edges = component
        .edges
        .iter()
        .map(|edge| Edge { curve: curve(edge), vertices: [edge.first, edge.last], faces: edge.faces.clone() })
        .collect();
    let (points, _) = component.vertices.as_chunks::<3>();
    let geometry = Geometry { faces, edges, vertices: points.to_vec() };
    let broken = || "The STEP file's edges do not hold together.".to_owned();
    let (line_points, _) = component.edge_points.as_chunks::<3>();
    let mut edge_lines = Vec::with_capacity(component.edge_ends.len());
    let mut start = 0usize;
    for end in &component.edge_ends {
        let end = *end as usize;
        edge_lines.push(line_points.get(start..end).ok_or_else(broken)?.to_vec());
        start = end;
    }
    if edge_lines.len() != geometry.edges.len() {
        return Err(broken());
    }
    Ok(Part { name: component.name.clone(), geometry, runs: runs(component)?, edge_lines })
}

impl StepModel {
    /// Each occurrence's frame in the file's.
    pub fn frames(&self) -> Vec<Frame3> {
        let mut frames: Vec<Frame3> = Vec::with_capacity(self.occurrences.len());
        for occurrence in &self.occurrences {
            let parent = occurrence.parent.and_then(|parent| frames.get(parent)).copied();
            frames.push(parent.map_or(occurrence.frame, |parent| parent.compose(&occurrence.frame)));
        }
        frames
    }

    /// The whole file as one part in the file's frame: every occurrence of a part placed where the
    /// tree puts it, its faces, edges and vertices numbered on after the ones before.
    pub fn flattened(&self, name: &str) -> Part {
        let placed = self.occurrences.iter().zip(self.frames()).filter_map(|(occurrence, frame)| {
            occurrence.part.and_then(|part| self.parts.get(part)).map(|part| (part, frame))
        });
        Part::merged(name, placed)
    }

    /// The occurrences whose parent is `parent` (None: the roots), by index, in the file's order.
    pub fn children(&self, parent: Option<usize>) -> Vec<usize> {
        let below = self.occurrences.iter().enumerate().filter(|(_, occurrence)| occurrence.parent == parent);
        below.map(|(index, _)| index).collect()
    }

    /// Its one part, where the file is one occurrence of one part; None for an assembly.
    pub fn single(&self) -> Option<&Part> {
        match self.occurrences.as_slice() {
            [StepOccurrence { part: Some(part), frame, .. }] if *frame == Frame3::IDENTITY => {
                self.parts.get(*part)
            }
            _ => None,
        }
    }
}

impl Part {
    /// `placed` parts as one named `name`, each where its frame puts it, its faces, edges and
    /// vertices numbered on after the ones before.
    pub fn merged<'a>(name: &str, placed: impl IntoIterator<Item = (&'a Part, Frame3)>) -> Part {
        let mut flat = Part { name: name.to_owned(), ..Part::default() };
        for (part, frame) in placed {
            let faces = flat.geometry.faces.len() as u32;
            let solids = flat.geometry.solids();
            flat.geometry.extend_placed(&part.geometry, &frame, solids);
            flat.edge_lines.extend(
                part.edge_lines.iter().map(|line| line.iter().map(|point| frame.apply(*point)).collect()),
            );
            flat.runs.extend(part.runs.iter().map(|run| Run {
                color: run.color,
                positions:
                    run.positions.as_chunks::<3>().0.iter().flat_map(|point| frame.apply(*point)).collect(),
                normals:
                    run.normals.as_chunks::<3>().0.iter().flat_map(|normal| frame.turn(*normal)).collect(),
                indices: run.indices.clone(),
                faces: run.faces.iter().map(|face| faces + face).collect(),
            }));
        }
        flat
    }
}

fn frame(matrix: &[f64; 12]) -> Frame3 {
    let column = |at: usize| [matrix[at], matrix[4 + at], matrix[8 + at]];
    Frame3 { origin: column(3), x: column(0), y: column(1), z: column(2) }
}

/// The model a STEP file holds; why not when it cannot be read or holds no part with a surface.
pub fn read_step(bytes: &[u8]) -> Result<StepModel, String> {
    let read = ffi::read_step(bytes, MESH_DEFLECTION, MESH_ANGLE).map_err(|error| error.what().to_owned())?;
    let parts = read.components.iter().map(part).collect::<Result<Vec<_>, _>>()?;
    if parts.iter().all(|part| part.runs.is_empty()) {
        return Err("The STEP file holds no surface to show.".to_owned());
    }
    let index = |value: i32, count: usize| usize::try_from(value).ok().filter(|index| *index < count);
    let occurrences = read
        .nodes
        .iter()
        .map(|node| StepOccurrence {
            name: node.name.clone(),
            parent: index(node.parent, read.nodes.len()),
            part: index(node.component, parts.len()),
            frame: frame(&node.transform),
        })
        .collect();
    Ok(StepModel { parts, occurrences })
}
