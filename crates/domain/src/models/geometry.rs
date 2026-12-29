//! A body: a model's exact geometry, where its file holds it (a STEP file's boundary
//! representation, ISO 10303-42), or the box body of a node without (`Geometry::box_body`): the
//! faces of its solids with the surfaces they lie on, the edges that bound them with their
//! curves, and the vertices those edges end at, in its own frame (mm, Z up). The display mesh
//! names each triangle's face (`_FACE` in its GLB, the index of the face here), so what is
//! picked on the mesh is a face of this. Anything that names a face, an edge, a vertex or a
//! named point of a setup names it by an `Entity` of a node (`GeometryRef`), and what is a
//! corner, a hole or a pin is asked of the body (`outside_corners`, `upright_cylinders`), never
//! tagged.

use std::fmt;

use openspindle_machine_contract::Invalid;
use serde::{Deserialize, Serialize};

use crate::geometry::rotation::Frame3;
use crate::geometry::vec3::{cross, dot, length, minus, plus, scaled, unit};
use crate::models::model::BoundingBox;
use crate::primitives::{Point3, check, validate_entity_id, validate_point3};

/// The most faces, edges or vertices a model's geometry keeps.
pub const FACE_LIMIT: usize = 200_000;

/// Which side of a cylindrical face its material is on: a hole's or a slot's (internal), or a
/// pin's or a boss's (external), as ASME Y14.5 calls a feature of size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureOfSize {
    Internal,
    External,
}

/// The surface a face lies on (ISO 10303-42 `elementary_surface`), placed by its STEP
/// `location` and `axis`; any other surface (B-spline, offset, swept) is `Freeform`, which a
/// face can be picked on but which says nothing more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Surface {
    /// `normal` points out of the material.
    Plane {
        location: Point3,
        normal: Point3,
    },
    CylindricalSurface {
        location: Point3,
        axis: Point3,
        radius: f64,
        feature: FeatureOfSize,
    },
    /// `radius` where the cone crosses the plane through `location`; `semi_angle` in radians.
    ConicalSurface {
        location: Point3,
        axis: Point3,
        radius: f64,
        semi_angle: f64,
    },
    SphericalSurface {
        location: Point3,
        radius: f64,
    },
    ToroidalSurface {
        location: Point3,
        axis: Point3,
        major_radius: f64,
        minor_radius: f64,
    },
    Freeform,
}

/// The curve an edge lies on (ISO 10303-42 `line`, `circle`); any other curve (an ellipse, a
/// B-spline) is `Freeform`, which an edge can be picked on but which says nothing more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Curve {
    Line,
    Circle { location: Point3, axis: Point3, radius: f64 },
    Freeform,
}

/// One face of a model's solids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Face {
    /// The solid it is a face of (ISO 10303-42 `manifold_solid_brep`), by its order in the file.
    pub solid: u32,
    pub surface: Surface,
    /// Its trimmed area, mm².
    pub area: f64,
    /// The centre of its area (ISO 10303-42 has none; OCCT's `BRepGProp::SurfaceProperties`).
    pub centroid: Point3,
    /// The edges that bound it, by index.
    pub edges: Vec<u32>,
}

/// One edge of a model's solids: the curve it lies on, between its two vertices (the same one
/// twice for a closed edge, a whole circle), and the faces it bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edge {
    pub curve: Curve,
    pub vertices: [u32; 2],
    pub faces: Vec<u32>,
}

/// A model's exact geometry: its faces, which its display mesh's triangles name by index, their
/// edges and the vertices those end at (ISO 10303-42 `vertex_point`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Geometry {
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    pub vertices: Vec<Point3>,
}

fn validate_unit(vector: &Point3) -> Result<(), Invalid> {
    validate_point3(vector)?;
    let length = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    check((length - 1.0).abs() < 1e-6, "A direction is a unit vector.")
}

fn validate_length(value: f64) -> Result<(), Invalid> {
    check(value.is_finite() && value > 0.0, "A radius is more than 0.")
}

impl Surface {
    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Plane { location, normal } => {
                validate_point3(location)?;
                validate_unit(normal)
            }
            Self::CylindricalSurface { location, axis, radius, .. } => {
                validate_point3(location)?;
                validate_unit(axis)?;
                validate_length(*radius)
            }
            Self::ConicalSurface { location, axis, radius, semi_angle } => {
                validate_point3(location)?;
                validate_unit(axis)?;
                check(radius.is_finite() && *radius >= 0.0, "A cone's radius is 0 or more.")?;
                check(semi_angle.is_finite(), "A cone's angle is a number.")
            }
            Self::SphericalSurface { location, radius } => {
                validate_point3(location)?;
                validate_length(*radius)
            }
            Self::ToroidalSurface { location, axis, major_radius, minor_radius } => {
                validate_point3(location)?;
                validate_unit(axis)?;
                validate_length(*major_radius)?;
                validate_length(*minor_radius)
            }
            Self::Freeform => Ok(()),
        }
    }
}

impl Surface {
    /// The same surface where `frame` places it.
    pub fn placed(self, frame: &Frame3) -> Self {
        let (at, turn) = (|point| frame.apply(point), |vector| frame.turn(vector));
        match self {
            Self::Plane { location, normal } => Self::Plane { location: at(location), normal: turn(normal) },
            Self::CylindricalSurface { location, axis, radius, feature } => {
                Self::CylindricalSurface { location: at(location), axis: turn(axis), radius, feature }
            }
            Self::ConicalSurface { location, axis, radius, semi_angle } => {
                Self::ConicalSurface { location: at(location), axis: turn(axis), radius, semi_angle }
            }
            Self::SphericalSurface { location, radius } => {
                Self::SphericalSurface { location: at(location), radius }
            }
            Self::ToroidalSurface { location, axis, major_radius, minor_radius } => {
                Self::ToroidalSurface { location: at(location), axis: turn(axis), major_radius, minor_radius }
            }
            Self::Freeform => Self::Freeform,
        }
    }
}

impl Curve {
    /// The same curve where `frame` places it.
    pub fn placed(self, frame: &Frame3) -> Self {
        match self {
            Self::Circle { location, axis, radius } => {
                Self::Circle { location: frame.apply(location), axis: frame.turn(axis), radius }
            }
            other => other,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Circle { location, axis, radius } => {
                validate_point3(location)?;
                validate_unit(axis)?;
                validate_length(*radius)
            }
            Self::Line | Self::Freeform => Ok(()),
        }
    }
}

impl Geometry {
    /// `other` where `frame` places it, added after its own faces, edges and vertices (its solids
    /// numbered on after `solids`).
    pub fn extend_placed(&mut self, other: &Geometry, frame: &Frame3, solids: u32) {
        let (faces, edges, vertices) =
            (self.faces.len() as u32, self.edges.len() as u32, self.vertices.len() as u32);
        self.faces.extend(other.faces.iter().map(|face| Face {
            solid: solids + face.solid,
            surface: face.surface.placed(frame),
            area: face.area,
            centroid: frame.apply(face.centroid),
            edges: face.edges.iter().map(|edge| edges + edge).collect(),
        }));
        self.edges.extend(other.edges.iter().map(|edge| Edge {
            curve: edge.curve.placed(frame),
            vertices: edge.vertices.map(|vertex| vertices + vertex),
            faces: edge.faces.iter().map(|face| faces + face).collect(),
        }));
        self.vertices.extend(other.vertices.iter().map(|vertex| frame.apply(*vertex)));
    }

    /// How many solids its faces are of.
    pub fn solids(&self) -> u32 {
        self.faces.iter().map(|face| face.solid + 1).max().unwrap_or(0)
    }

    /// All of it where `frame` places it.
    pub fn placed(&self, frame: &Frame3) -> Geometry {
        let mut placed = Geometry::default();
        placed.extend_placed(self, frame, 0);
        placed
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        let limit = format!("A model has at most {FACE_LIMIT} faces, edges and vertices each.");
        check(
            self.faces.len() <= FACE_LIMIT
                && self.edges.len() <= FACE_LIMIT
                && self.vertices.len() <= FACE_LIMIT,
            &limit,
        )?;
        let (edges, faces, vertices) = (self.edges.len(), self.faces.len(), self.vertices.len());
        let below = |index: &u32, count: usize| (*index as usize) < count;
        for face in &self.faces {
            face.surface.validate()?;
            check(face.area.is_finite() && face.area >= 0.0, "A face's area is 0 or more.")?;
            validate_point3(&face.centroid)?;
            check(face.edges.iter().all(|edge| below(edge, edges)), "A face names an edge it lacks.")?;
        }
        for edge in &self.edges {
            edge.curve.validate()?;
            check(
                edge.vertices.iter().all(|vertex| below(vertex, vertices)),
                "An edge names a vertex it lacks.",
            )?;
            check(edge.faces.iter().all(|face| below(face, faces)), "An edge names a face it lacks.")?;
        }
        self.vertices.iter().try_for_each(validate_point3)
    }
}

/// What a point a pick can take on an entity of a body is of it (`Geometry::points_of`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointRole {
    /// A vertex, or a corner of a box.
    Vertex,
    /// The middle of a line, or of a box's edge.
    Midpoint,
    /// A circle's centre, a sphere's, the centre of a plane's area, or of a box's face or the box.
    Center,
}

/// A point a pick can take on an entity of a body, in the body's frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPoint {
    pub position: Point3,
    pub role: PointRole,
}

/// The points a pick can take on a box taken whole: its corners, the middles of its edges, the
/// centres of its faces and its centre.
pub fn box_points(bounds: &BoundingBox) -> Vec<BodyPoint> {
    let (min, max) = (bounds.min, bounds.max);
    let mid = scaled(plus(min, max), 0.5);
    let mut points = Vec::new();
    for x in 0..3 {
        for y in 0..3 {
            for z in 0..3 {
                let pick = |axis: usize, at: usize| [min[axis], mid[axis], max[axis]][at];
                // How many of its coordinates are a middle: none at a corner, one on an edge's
                // middle, two at a face's centre, three at the box's.
                let middles = [x, y, z].iter().filter(|at| **at == 1).count();
                let role = match middles {
                    0 => PointRole::Vertex,
                    1 => PointRole::Midpoint,
                    _ => PointRole::Center,
                };
                points.push(BodyPoint { position: [pick(0, x), pick(1, y), pick(2, z)], role });
            }
        }
    }
    points
}

/// What of a node a reference names: a face, an edge or a vertex of its body (its `Geometry`, by
/// index), one of its named points (`Point::id`), or its Origin. Files write `{"face": 4}`,
/// `{"edge": 2}`, `{"vertex": 7}`, `{"point": "dowel-1"}` and `"origin"`.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Entity {
    Face(u32),
    Edge(u32),
    Vertex(u32),
    Point(String),
    #[default]
    Origin,
}

impl Entity {
    /// The named point `id`.
    pub fn point(id: &str) -> Self {
        Self::Point(id.to_owned())
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        match self {
            Self::Point(id) => validate_entity_id(id),
            _ => Ok(()),
        }
    }
}

impl fmt::Display for Entity {
    /// "Face 4", "Edge 2", "Vertex 7", "dowel-1", "Origin".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Face(index) => write!(f, "Face {index}"),
            Self::Edge(index) => write!(f, "Edge {index}"),
            Self::Vertex(index) => write!(f, "Vertex {index}"),
            Self::Point(id) => f.write_str(id),
            Self::Origin => f.write_str("Origin"),
        }
    }
}

/// How far from parallel two unit vectors may be and count as parallel: 1 less their dot.
const PARALLEL: f64 = 1e-6;

/// How far off a plane a point may be and count as on it, mm.
const ON: f64 = 1e-6;

/// `point` moved onto the line through `location` along `axis`.
fn on_axis(location: Point3, axis: Point3, point: Point3) -> Point3 {
    plus(location, scaled(axis, dot(minus(point, location), axis)))
}

impl Geometry {
    /// Where `entity` is in its frame, and its direction there where it has one: a plane's
    /// centroid and outward normal; a cylinder's, a cone's or a torus's axis, where it passes the
    /// centroid (a sphere's centre, with none); a freeform face's centroid; a line's middle and
    /// direction; a circle's centre and axis; a freeform edge's middle; a vertex. None for a named
    /// point or the Origin, and for an index it has not.
    pub fn spot(&self, entity: &Entity) -> Option<(Point3, Option<Point3>)> {
        match entity {
            Entity::Face(index) => {
                let face = self.faces.get(*index as usize)?;
                Some(match face.surface {
                    Surface::Plane { normal, .. } => (face.centroid, Some(normal)),
                    Surface::CylindricalSurface { location, axis, .. }
                    | Surface::ConicalSurface { location, axis, .. }
                    | Surface::ToroidalSurface { location, axis, .. } => {
                        (on_axis(location, axis, face.centroid), Some(axis))
                    }
                    Surface::SphericalSurface { location, .. } => (location, None),
                    Surface::Freeform => (face.centroid, None),
                })
            }
            Entity::Edge(index) => {
                let edge = self.edges.get(*index as usize)?;
                let from = *self.vertices.get(edge.vertices[0] as usize)?;
                let to = *self.vertices.get(edge.vertices[1] as usize)?;
                let middle = scaled(plus(from, to), 0.5);
                Some(match edge.curve {
                    Curve::Line => (middle, (length(minus(to, from)) > 0.0).then(|| unit(minus(to, from)))),
                    Curve::Circle { location, axis, .. } => (location, Some(axis)),
                    Curve::Freeform => (middle, None),
                })
            }
            Entity::Vertex(index) => self.vertices.get(*index as usize).map(|at| (*at, None)),
            Entity::Point(_) | Entity::Origin => None,
        }
    }

    /// Whether `entity` is a face, an edge or a vertex it has.
    pub fn has(&self, entity: &Entity) -> bool {
        match entity {
            Entity::Face(index) => (*index as usize) < self.faces.len(),
            Entity::Edge(index) => (*index as usize) < self.edges.len(),
            Entity::Vertex(index) => (*index as usize) < self.vertices.len(),
            Entity::Point(_) | Entity::Origin => false,
        }
    }

    /// The points of `entity` a pick can take, in its frame, each once: a vertex itself; an
    /// edge's ends, a line's middle and a circle's centre; a face's vertices, the middles of its
    /// lines, the centres of its circles and, for a plane, the centre of its area, for a sphere
    /// its centre. None for a named point or the Origin, and for an index it has not.
    pub fn points_of(&self, entity: &Entity) -> Vec<BodyPoint> {
        let mut points = Vec::new();
        let mut add = |position: Point3, role: PointRole| {
            if !points.iter().any(|point: &BodyPoint| point.position == position) {
                points.push(BodyPoint { position, role });
            }
        };
        let edge_points = |edge: &Edge, add: &mut dyn FnMut(Point3, PointRole)| {
            let ends = edge.vertices.map(|vertex| self.vertices.get(vertex as usize).copied());
            for end in ends.into_iter().flatten() {
                add(end, PointRole::Vertex);
            }
            match (edge.curve, ends) {
                (Curve::Line, [Some(from), Some(to)]) => {
                    add(scaled(plus(from, to), 0.5), PointRole::Midpoint)
                }
                (Curve::Circle { location, .. }, _) => add(location, PointRole::Center),
                _ => {}
            }
        };
        match entity {
            Entity::Vertex(index) => {
                if let Some(at) = self.vertices.get(*index as usize) {
                    add(*at, PointRole::Vertex);
                }
            }
            Entity::Edge(index) => {
                if let Some(edge) = self.edges.get(*index as usize) {
                    edge_points(edge, &mut add);
                }
            }
            Entity::Face(index) => {
                let Some(face) = self.faces.get(*index as usize) else { return points };
                for edge in face.edges.iter().filter_map(|edge| self.edges.get(*edge as usize)) {
                    edge_points(edge, &mut add);
                }
                match face.surface {
                    Surface::Plane { .. } => add(face.centroid, PointRole::Center),
                    Surface::SphericalSurface { location, .. } => add(location, PointRole::Center),
                    _ => {}
                }
            }
            Entity::Point(_) | Entity::Origin => {}
        }
        points
    }

    /// The length of edge `edge`: a line's between its ends; a circle's along it, all the way
    /// round for a closed one, and for an arc the way that passes `through` (a point of it away
    /// from its ends). None for a freeform curve, for an arc without `through`, and for an index
    /// it has not.
    pub fn edge_length(&self, edge: u32, through: Option<Point3>) -> Option<f64> {
        let edge = self.edges.get(edge as usize)?;
        let from = *self.vertices.get(edge.vertices[0] as usize)?;
        let to = *self.vertices.get(edge.vertices[1] as usize)?;
        match edge.curve {
            Curve::Line => Some(length(minus(to, from))),
            Curve::Freeform => None,
            Curve::Circle { radius, .. } if edge.vertices[0] == edge.vertices[1] => {
                Some(std::f64::consts::TAU * radius)
            }
            Curve::Circle { location, axis, radius } => {
                // The turn about the axis from `from` to a point, 0 to a whole turn.
                let (a, b) = (unit(minus(from, location)), cross(axis, unit(minus(from, location))));
                let turn = |point: Point3| {
                    let at = minus(point, location);
                    dot(at, b).atan2(dot(at, a)).rem_euclid(std::f64::consts::TAU)
                };
                let sweep = turn(to);
                Some(radius * if turn(through?) <= sweep { sweep } else { std::f64::consts::TAU - sweep })
            }
        }
    }

    /// The outward normal of a face that is a plane.
    pub fn plane_normal(&self, face: u32) -> Option<Point3> {
        match self.faces.get(face as usize)?.surface {
            Surface::Plane { normal, .. } => Some(normal),
            _ => None,
        }
    }

    /// The vertices of a face: its edges' ends, each once.
    pub fn face_vertices(&self, face: u32) -> Vec<u32> {
        let mut found: Vec<u32> = Vec::new();
        let edges = self.faces.get(face as usize).map_or(&[][..], |face| &face.edges[..]);
        for edge in edges.iter().filter_map(|edge| self.edges.get(*edge as usize)) {
            for vertex in edge.vertices {
                if !found.contains(&vertex) {
                    found.push(vertex);
                }
            }
        }
        found
    }

    /// The edges that end at each vertex.
    fn vertex_edges(&self) -> Vec<Vec<u32>> {
        let mut at = vec![Vec::new(); self.vertices.len()];
        for (index, edge) in self.edges.iter().enumerate() {
            let [from, to] = edge.vertices;
            for vertex in if from == to { vec![from] } else { vec![from, to] } {
                if let Some(edges) = at.get_mut(vertex as usize) {
                    edges.push(index as u32);
                }
            }
        }
        at
    }

    /// The vertices that are outside corners facing `up` (a unit vector in its frame): three
    /// planes meet there, one facing up, and every edge from it runs into all three's material,
    /// as at a box's top corner.
    pub fn outside_corners(&self, up: Point3) -> Vec<u32> {
        let mut corners = Vec::new();
        for (vertex, edges) in self.vertex_edges().iter().enumerate() {
            let mut faces: Vec<u32> =
                edges.iter().flat_map(|edge| self.edges[*edge as usize].faces.iter().copied()).collect();
            faces.sort_unstable();
            faces.dedup();
            let normals: Option<Vec<Point3>> = faces.iter().map(|face| self.plane_normal(*face)).collect();
            let Some(normals) = normals.filter(|normals| normals.len() == 3) else { continue };
            if edges.is_empty() || !normals.iter().any(|normal| dot(*normal, up) >= 1.0 - PARALLEL) {
                continue;
            }
            let here = self.vertices[vertex];
            let inward = edges.iter().all(|edge| {
                let ends = self.edges[*edge as usize].vertices;
                let other = if ends[0] as usize == vertex { ends[1] } else { ends[0] };
                let along = minus(self.vertices[other as usize], here);
                normals.iter().all(|normal| dot(along, *normal) <= ON)
            });
            if inward {
                corners.push(vertex as u32);
            }
        }
        corners
    }

    /// The line edges along `up` (a unit vector in its frame) where two planes square to it meet:
    /// outside where `convex` (each plane's other vertices behind the other plane, as a box's
    /// upright edge), else inside (in front of it, as where two walls of a pocket meet).
    pub fn upright_edges(&self, up: Point3, convex: bool) -> Vec<u32> {
        let mut found = Vec::new();
        for (index, edge) in self.edges.iter().enumerate() {
            let &[a, b] = edge.faces.as_slice() else { continue };
            if edge.curve != Curve::Line {
                continue;
            }
            let Some((_, Some(direction))) = self.spot(&Entity::Edge(index as u32)) else { continue };
            if dot(direction, up).abs() < 1.0 - PARALLEL {
                continue;
            }
            let (Some(normal_a), Some(normal_b)) = (self.plane_normal(a), self.plane_normal(b)) else {
                continue;
            };
            let square = |normal: Point3| dot(normal, up).abs() <= PARALLEL.sqrt();
            if !square(normal_a) || !square(normal_b) {
                continue;
            }
            let start = self.vertices[edge.vertices[0] as usize];
            let ahead = |face: u32, normal: Point3| -> Vec<f64> {
                self.face_vertices(face)
                    .into_iter()
                    .filter(|vertex| !edge.vertices.contains(vertex))
                    .map(|vertex| dot(minus(self.vertices[vertex as usize], start), normal))
                    .collect()
            };
            let reach: Vec<f64> = ahead(b, normal_a).into_iter().chain(ahead(a, normal_b)).collect();
            if reach.is_empty() {
                continue;
            }
            let outside = reach.iter().all(|value| *value <= ON);
            let inside = reach.iter().all(|value| *value >= -ON) && reach.iter().any(|value| *value > ON);
            if (convex && outside) || (!convex && inside) {
                found.push(index as u32);
            }
        }
        found
    }

    /// The faces that are cylinders along `up` (a unit vector in its frame) of `feature`: holes
    /// (internal) or pins (external) standing up.
    pub fn upright_cylinders(&self, up: Point3, feature: FeatureOfSize) -> Vec<u32> {
        let upright = |index: u32| match self.faces[index as usize].surface {
            Surface::CylindricalSurface { axis, feature: of, .. } => {
                of == feature && dot(axis, up).abs() >= 1.0 - PARALLEL && self.opposed(index)
            }
            _ => false,
        };
        (0..self.faces.len() as u32).filter(|index| upright(*index)).collect()
    }

    /// Whether a cylindrical face goes at least half way round its axis, so it has opposed
    /// points as a feature of size does (ASME Y14.5): a hole, a pin, or one half of one a file
    /// splits in two; not a fillet's quarter round. Its angle round the axis is its area over its
    /// radius and its length along the axis, between the circles that bound it.
    fn opposed(&self, face: u32) -> bool {
        let face = &self.faces[face as usize];
        let Surface::CylindricalSurface { axis, radius, .. } = face.surface else { return false };
        let along: Vec<f64> = face
            .edges
            .iter()
            .filter_map(|edge| match self.edges.get(*edge as usize)?.curve {
                Curve::Circle { location, .. } => Some(dot(location, axis)),
                _ => None,
            })
            .collect();
        let (Some(low), Some(high)) =
            (along.iter().copied().reduce(f64::min), along.iter().copied().reduce(f64::max))
        else {
            return false;
        };
        let length = high - low;
        length > ON && face.area / (radius * length) >= std::f64::consts::PI * (1.0 - 1e-3)
    }

    /// Where a cylinder's axis meets its end furthest along `up`: the centre of the highest
    /// circle that bounds it, as a hole's rim or a pin's top.
    pub fn rim(&self, face: u32, up: Point3) -> Option<Point3> {
        let face = self.faces.get(face as usize)?;
        face.edges
            .iter()
            .filter_map(|edge| match self.edges.get(*edge as usize)?.curve {
                Curve::Circle { location, .. } => Some(location),
                _ => None,
            })
            .max_by(|a, b| dot(*a, up).total_cmp(&dot(*b, up)))
    }

    /// How far it reaches along `up`: the highest of its vertices.
    pub fn top(&self, up: Point3) -> Option<f64> {
        self.vertices.iter().map(|vertex| dot(*vertex, up)).reduce(f64::max)
    }

    /// The faces of its top: the planes facing `up` (a unit vector in its frame) as high as it
    /// reaches.
    pub fn top_faces(&self, up: Point3) -> Vec<u32> {
        let Some(top) = self.top(up) else { return Vec::new() };
        (0..self.faces.len() as u32)
            .filter(|face| {
                self.plane_normal(*face).is_some_and(|normal| dot(normal, up) >= 1.0 - PARALLEL)
                    && (dot(self.faces[*face as usize].centroid, up) - top).abs() <= ON
            })
            .collect()
    }

    /// The straight edges of its top (`top_faces`): what an outline traces and a straightness
    /// inspection measures.
    pub fn top_edges(&self, up: Point3) -> Vec<u32> {
        let mut found: Vec<u32> = Vec::new();
        for face in self.top_faces(up) {
            for edge in &self.faces[face as usize].edges {
                if self.edges[*edge as usize].curve == Curve::Line && !found.contains(edge) {
                    found.push(*edge);
                }
            }
        }
        found
    }

    /// The box body of `bounds`: its six faces (`BoxFace`), twelve edges (`box_edge`) and eight
    /// corners (`box_vertex`), one solid. What a node offers that has no exact geometry: a GLB's,
    /// a plain box's, an assembly's.
    pub fn box_body(bounds: &BoundingBox) -> Geometry {
        let corner = |index: u32| {
            [0, 1, 2].map(|axis| if index & (1 << axis) != 0 { bounds.max[axis] } else { bounds.min[axis] })
        };
        let vertices: Vec<Point3> = (0..8).map(corner).collect();
        let mut edges = Vec::new();
        for along in 0..3 {
            let [a, b] = others(along);
            for index in 0..4u32 {
                let mut max = [false; 3];
                max[a] = index & 1 != 0;
                max[b] = index & 2 != 0;
                let from = vertex_index(max);
                max[along] = true;
                let faces = vec![face_index(a, max[a]), face_index(b, max[b])];
                edges.push(Edge { curve: Curve::Line, vertices: [from, vertex_index(max)], faces });
            }
        }
        let size = bounds.size();
        let middle = [0, 1, 2].map(|axis| (bounds.min[axis] + bounds.max[axis]) / 2.0);
        let faces = BOX_FACES
            .iter()
            .map(|face| {
                let (axis, at_max) = face.side();
                let mut normal = [0.0; 3];
                normal[axis] = if at_max { 1.0 } else { -1.0 };
                let mut centroid = middle;
                centroid[axis] = if at_max { bounds.max[axis] } else { bounds.min[axis] };
                let [a, b] = others(axis);
                let index = face_index(axis, at_max);
                let bounding = edges.iter().enumerate().filter(|(_, edge)| edge.faces.contains(&index));
                Face {
                    solid: 0,
                    surface: Surface::Plane { location: centroid, normal },
                    area: size[a] * size[b],
                    centroid,
                    edges: bounding.map(|(edge, _)| edge as u32).collect(),
                }
            })
            .collect();
        Geometry { faces, edges, vertices }
    }
}

/// The faces of a box body (`Geometry::box_body`) in its order, square to X, Y and Z at their
/// min and max, as the Fusion view cube names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoxFace {
    Left,
    Right,
    Front,
    Back,
    Bottom,
    Top,
}

pub const BOX_FACES: [BoxFace; 6] =
    [BoxFace::Left, BoxFace::Right, BoxFace::Front, BoxFace::Back, BoxFace::Bottom, BoxFace::Top];

impl BoxFace {
    pub const fn entity(self) -> Entity {
        Entity::Face(self as u32)
    }

    /// The axis it is square to, and whether it is at that axis's max.
    pub const fn side(self) -> (usize, bool) {
        (self as usize / 2, self as usize % 2 == 1)
    }
}

/// The other two axes of `axis`, in order.
const fn others(axis: usize) -> [usize; 2] {
    match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    }
}

const fn vertex_index(max: [bool; 3]) -> u32 {
    max[0] as u32 | (max[1] as u32) << 1 | (max[2] as u32) << 2
}

const fn face_index(axis: usize, max: bool) -> u32 {
    axis as u32 * 2 + max as u32
}

/// A box body's corner at each axis's max (true) or min.
pub const fn box_vertex(max: [bool; 3]) -> Entity {
    Entity::Vertex(vertex_index(max))
}

/// A box body's edge along the axis `along`, at the other two axes' max (true) or min
/// (`max[along]` is not read).
pub const fn box_edge(along: usize, max: [bool; 3]) -> Entity {
    let [a, b] = others(along);
    Entity::Edge(along as u32 * 4 + max[a] as u32 + 2 * max[b] as u32)
}

/// What a box body's entity is called by where it is on the box: "Top", "Front Left",
/// "Back Right Top"; None for an index a box body has not, a named point or the Origin.
pub fn box_entity_name(entity: &Entity) -> Option<String> {
    // Each axis at its min (Some(false)), its max (Some(true)) or free (None).
    let sides: [Option<bool>; 3] = match *entity {
        Entity::Face(index) if index < 6 => {
            let mut sides = [None; 3];
            sides[index as usize / 2] = Some(index % 2 == 1);
            sides
        }
        Entity::Edge(index) if index < 12 => {
            let along = index as usize / 4;
            let [a, b] = others(along);
            let mut sides = [None; 3];
            sides[a] = Some(index % 2 == 1);
            sides[b] = Some(index % 4 >= 2);
            sides
        }
        Entity::Vertex(index) if index < 8 => [0, 1, 2].map(|axis| Some(index & (1 << axis) != 0)),
        _ => return None,
    };
    let word = |axis: usize, low: &'static str, high: &'static str| {
        sides[axis].map(|max| if max { high } else { low })
    };
    let words: Vec<&str> = [word(1, "Front", "Back"), word(0, "Left", "Right"), word(2, "Bottom", "Top")]
        .into_iter()
        .flatten()
        .collect();
    Some(words.join(" "))
}
