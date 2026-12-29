//! A probing strategy's picture as a scene: its parts as machined aluminium
//! with their edges drawn, its moves as thin tubes among them, a muted disc on every surface it
//! touches, and its probe where it starts, as the 3D view draws the tool. Every picture is drawn at one scale, so the
//! probe is the same size in all, with the probe's tip in its middle; a flow's tiles frame the
//! whole sample from in front and above, so that each shows where on it its choice is.

use std::sync::Arc;

use openspindle_mesh::{Aabb, MeshData, Rgba};
use openspindle_ports::{ScenePart, StrategyScene};
use openspindle_scene::{
    Finish, HALF_HEIGHT, Mat4, OrbitCamera, Palette, Projection, Scene, Solid, ToolPart, ToolSolid, Vec3,
};

/// The picture's size in points, drawn at twice that in pixels.
pub const PICTURE: [f32; 2] = [240.0, 160.0];
pub const PICTURE_SCALE: f32 = 2.0;

/// How tall every picture's view is, mm: a corner's, a bore's and a boss's touches fit around the
/// tip, close enough to see the ball touch.
const VIEW: f32 = 22.0;
/// The parts' finish: machined aluminium, a shade darker than the domain's `MACHINED_ALUMINIUM`
/// and less metallic, so that its tops are not blown out and the faces away from the lights
/// stay light.
const ALUMINIUM: Finish = Finish::plain(Rgba::hex(0xc9cdd2), 0.45, 0.42);
/// A tool's flutes and shaft as the 3D view finishes them (metallic, roughness).
const FLUTES: (f32, f32) = (0.55, 0.35);
const SHAFT: (f32, f32) = (0.55, 0.3);
/// A search's tube's radius, mm.
const LINE: f32 = 0.14;
/// A touch's cone's height and its base's radius, mm, as the 3D view's (`HEIGHT`, a 0.28 share
/// of it).
const CONE: (f32, f32) = (2.4, 0.67);
/// How far round from the front and down from above a flow's tiles look, degrees.
const TILE_YAW: f32 = 20.0;
const TILE_PITCH: f32 = 55.0;
/// How opaque a tile draws the probe: what it stands in front of shows through it.
const TILE_PROBE: f32 = 0.3;
/// Facets around a round part, a disc and around a move's tube.
const ROUND: usize = 64;
const DISC: usize = 32;
const TUBE: usize = 10;
/// How far the camera stands back from what it frames: only the clipping depends on it.
const DISTANCE: f32 = 500.0;

fn point(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

/// A mesh built face by face.
#[derive(Default)]
struct Builder {
    mesh: MeshData,
}

impl Builder {
    fn vertex(&mut self, position: Vec3, normal: Vec3) -> u32 {
        let index = u32::try_from(self.mesh.positions.len()).unwrap_or(u32::MAX);
        self.mesh.positions.push(position.to_array());
        self.mesh.normals.push(normal.normalize_or_zero().to_array());
        index
    }

    /// A triangle facing `outward`, wound counter-clockwise from that side.
    fn triangle(&mut self, [a, b, c]: [u32; 3], outward: Vec3) {
        let at = |i: u32| Vec3::from_array(self.mesh.positions[i as usize]);
        let facing = (at(b) - at(a)).cross(at(c) - at(a)).dot(outward);
        match facing < 0.0 {
            true => self.mesh.indices.extend([a, c, b]),
            false => self.mesh.indices.extend([a, b, c]),
        }
    }

    /// A flat quad `corners` in order around it, facing `normal`.
    fn quad(&mut self, corners: [Vec3; 4], normal: Vec3) {
        let [a, b, c, d] = corners.map(|corner| self.vertex(corner, normal));
        self.triangle([a, b, c], normal);
        self.triangle([a, c, d], normal);
    }

    fn crease(&mut self, a: Vec3, b: Vec3) {
        self.mesh.creases.push([a.to_array(), b.to_array()]);
    }

    /// A ring's edges as creases.
    fn crease_ring(&mut self, ring: &[Vec3]) {
        for (i, &a) in ring.iter().enumerate() {
            self.crease(a, ring[(i + 1) % ring.len()]);
        }
    }

    fn finish(mut self) -> Arc<MeshData> {
        let bounds = Aabb::of_points(self.mesh.positions.iter().map(|p| Vec3::from_array(*p)));
        self.mesh.bounds = bounds.unwrap_or_default();
        Arc::new(self.mesh)
    }
}

/// A box's six faces and twelve edges; without its top face when `open_top`.
fn add_box(builder: &mut Builder, min: Vec3, max: Vec3, open_top: bool) {
    let corner = |x: bool, y: bool, z: bool| {
        Vec3::new(if x { max.x } else { min.x }, if y { max.y } else { min.y }, if z { max.z } else { min.z })
    };
    let (f, t) = (false, true);
    builder.quad([corner(f, f, f), corner(t, f, f), corner(t, f, t), corner(f, f, t)], -Vec3::Y);
    builder.quad([corner(t, t, f), corner(f, t, f), corner(f, t, t), corner(t, t, t)], Vec3::Y);
    builder.quad([corner(f, t, f), corner(f, f, f), corner(f, f, t), corner(f, t, t)], -Vec3::X);
    builder.quad([corner(t, f, f), corner(t, t, f), corner(t, t, t), corner(t, f, t)], Vec3::X);
    builder.quad([corner(f, f, f), corner(f, t, f), corner(t, t, f), corner(t, f, f)], -Vec3::Z);
    if !open_top {
        builder.quad([corner(f, f, t), corner(t, f, t), corner(t, t, t), corner(f, t, t)], Vec3::Z);
    }
    for z in [f, t] {
        builder.crease(corner(f, f, z), corner(t, f, z));
        builder.crease(corner(t, f, z), corner(t, t, z));
        builder.crease(corner(t, t, z), corner(f, t, z));
        builder.crease(corner(f, t, z), corner(f, f, z));
    }
    for (x, y) in [(f, f), (t, f), (t, t), (f, t)] {
        builder.crease(corner(x, y, f), corner(x, y, t));
    }
}

/// A circle of `facets` points about `centre` at height `z`, from +X counter-clockwise.
fn circle(centre: [f32; 2], radius: f32, z: f32, facets: usize) -> Vec<Vec3> {
    (0..facets)
        .map(|i| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / facets as f32).sin_cos();
            Vec3::new(centre[0] + radius * cos, centre[1] + radius * sin, z)
        })
        .collect()
}

/// A round wall from `bottom` to `top`, shaded smooth, facing out of its axis or (`inward`) into
/// it; its rims are creases.
fn add_wall(builder: &mut Builder, centre: [f32; 2], radius: f32, (bottom, top): (f32, f32), inward: bool) {
    let lower = circle(centre, radius, bottom, ROUND);
    let upper = circle(centre, radius, top, ROUND);
    let axis = |p: Vec3| Vec3::new(p.x - centre[0], p.y - centre[1], 0.0) * if inward { -1.0 } else { 1.0 };
    let ring: Vec<[u32; 2]> = lower
        .iter()
        .zip(&upper)
        .map(|(&l, &u)| [builder.vertex(l, axis(l)), builder.vertex(u, axis(u))])
        .collect();
    for i in 0..ROUND {
        let ([a, b], [c, d]) = (ring[i], ring[(i + 1) % ROUND]);
        let mid = (lower[i] + lower[(i + 1) % ROUND]) * 0.5;
        builder.triangle([a, c, d], axis(mid));
        builder.triangle([a, d, b], axis(mid));
    }
    builder.crease_ring(&lower);
    builder.crease_ring(&upper);
}

/// A flat disc facing `normal`, both of its sides (a fan about its centre).
fn add_disc(builder: &mut Builder, centre: Vec3, normal: Vec3, radius: f32, both: bool) {
    let (u, v) = normal.any_orthonormal_pair();
    let rim: Vec<Vec3> = (0..DISC)
        .map(|i| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / DISC as f32).sin_cos();
            centre + (u * cos + v * sin) * radius
        })
        .collect();
    let sides = [normal, -normal];
    for &facing in &sides[..if both { 2 } else { 1 }] {
        let middle = builder.vertex(centre, facing);
        let ring: Vec<u32> = rim.iter().map(|&p| builder.vertex(p, facing)).collect();
        for i in 0..DISC {
            builder.triangle([middle, ring[i], ring[(i + 1) % DISC]], facing);
        }
    }
}

/// A box with a round hole down from its top to `floor`: the block under the floor, and above
/// it the outer walls, the top around the hole and the hole's wall.
fn add_bore(builder: &mut Builder, min: Vec3, max: Vec3, centre: [f32; 2], radius: f32, floor: f32) {
    add_box(builder, min, Vec3::new(max.x, max.y, floor), false);
    add_box(builder, Vec3::new(min.x, min.y, floor), max, true);
    add_wall(builder, centre, radius, (floor, max.z), true);
    // The top around the hole: from each point of the hole's rim out to where its direction meets
    // the box's edge, the corners among the directions so that each step meets one side.
    let corners = [(min.x, min.y), (max.x, min.y), (max.x, max.y), (min.x, max.y)]
        .map(|(x, y)| (y - centre[1]).atan2(x - centre[0]).rem_euclid(std::f32::consts::TAU));
    let mut angles: Vec<f32> =
        (0..ROUND).map(|i| std::f32::consts::TAU * i as f32 / ROUND as f32).chain(corners).collect();
    angles.sort_by(f32::total_cmp);
    let edge = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        let reach = |lo: f32, hi: f32, at: f32, d: f32| match d {
            d if d > 1e-6 => (hi - at) / d,
            d if d < -1e-6 => (lo - at) / d,
            _ => f32::INFINITY,
        };
        let t = reach(min.x, max.x, centre[0], cos).min(reach(min.y, max.y, centre[1], sin));
        Vec3::new(centre[0] + cos * t, centre[1] + sin * t, max.z)
    };
    let rim = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        Vec3::new(centre[0] + radius * cos, centre[1] + radius * sin, max.z)
    };
    for (i, &a) in angles.iter().enumerate() {
        let b = angles[(i + 1) % angles.len()];
        builder.quad([rim(a), edge(a), edge(b), rim(b)], Vec3::Z);
    }
}

/// A cylinder standing from `bottom` to `top`, its caps flat.
fn add_cylinder(builder: &mut Builder, centre: [f32; 2], radius: f32, bottom: f32, top: f32, caps: bool) {
    add_wall(builder, centre, radius, (bottom, top), false);
    if caps {
        add_disc(builder, Vec3::new(centre[0], centre[1], top), Vec3::Z, radius, false);
        add_disc(builder, Vec3::new(centre[0], centre[1], bottom), -Vec3::Z, radius, false);
    }
}

/// A ball of `columns` facets around and `rings` from pole to pole, shaded smooth.
fn add_sphere(builder: &mut Builder, centre: Vec3, radius: f32, columns: usize, rings: usize) {
    let mut rows: Vec<Vec<u32>> = Vec::with_capacity(rings + 1);
    for ring in 0..=rings {
        let (sin_t, cos_t) = (std::f32::consts::PI * ring as f32 / rings as f32).sin_cos();
        rows.push(
            (0..=columns)
                .map(|column| {
                    let (sin_p, cos_p) = (std::f32::consts::TAU * column as f32 / columns as f32).sin_cos();
                    let normal = Vec3::new(sin_t * cos_p, sin_t * sin_p, cos_t);
                    builder.vertex(centre + normal * radius, normal)
                })
                .collect(),
        );
    }
    for ring in 0..rings {
        for column in 0..columns {
            let (a, b) = (rows[ring][column], rows[ring][column + 1]);
            let (c, d) = (rows[ring + 1][column + 1], rows[ring + 1][column]);
            let at = |i: u32| Vec3::from_array(builder.mesh.positions[i as usize]);
            let outward = (at(a) + at(b) + at(c) + at(d)) * 0.25 - centre;
            builder.triangle([a, b, c], outward);
            builder.triangle([a, c, d], outward);
        }
    }
}

/// A cone on its tip at `tip`, its base `out` from it (a unit vector), capped: a touch's cone,
/// pointing into the surface it touches.
fn add_cone(builder: &mut Builder, tip: Vec3, out: Vec3) {
    let (height, radius) = CONE;
    let (u, v) = out.any_orthonormal_pair();
    let base = tip + out * height;
    let around = |i: usize| {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / DISC as f32).sin_cos();
        u * cos + v * sin
    };
    // Its side's normals lean out from its axis by its slope.
    let slope = radius / height;
    for i in 0..DISC {
        let (a, b) = (around(i), around((i + 1) % DISC));
        let normal = |n: Vec3| (n - out * slope).normalize();
        let apex = builder.vertex(tip, normal(a + b));
        let p = builder.vertex(base + a * radius, normal(a));
        let q = builder.vertex(base + b * radius, normal(b));
        builder.triangle([apex, p, q], normal(a + b));
    }
    add_disc(builder, base, out, radius, false);
}

/// A thin round tube from `a` to `b`, with a ball at each end so that tubes meeting at a corner
/// join.
fn add_tube(builder: &mut Builder, a: Vec3, b: Vec3, radius: f32) {
    let along = b - a;
    if along.length() > 1e-4 {
        let (u, v) = along.normalize().any_orthonormal_pair();
        let around = |i: usize| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / TUBE as f32).sin_cos();
            u * cos + v * sin
        };
        let ring: Vec<[u32; 2]> = (0..TUBE)
            .map(|i| {
                let n = around(i);
                [builder.vertex(a + n * radius, n), builder.vertex(b + n * radius, n)]
            })
            .collect();
        for i in 0..TUBE {
            let ([p, q], [r, s]) = (ring[i], ring[(i + 1) % TUBE]);
            let out = around(i) + around((i + 1) % TUBE);
            builder.triangle([p, r, s], out);
            builder.triangle([p, s, q], out);
        }
    }
    for end in [a, b] {
        add_sphere(builder, end, radius, TUBE, TUBE / 2);
    }
}

/// A solid of `mesh`, with its edges drawn (the parts) or smooth (the probe, the paths, the
/// touches).
fn solid(mesh: Arc<MeshData>, finish: Finish, edges: bool) -> Solid {
    Solid {
        fallback: mesh.bounds,
        mesh: Some(mesh),
        placement: Mat4::IDENTITY,
        finish,
        edges,
        own_colours: false,
        pick: None,
        pick_through: false,
    }
}

/// The picture's camera. Any picture but a tile looks isometrically (from the front right, above,
/// at equal angles to the axes) at the probe's tip, at the one scale every picture is drawn at
/// (`VIEW` tall), so that the probe is the same size in all of them. A flow's tile looks from in
/// front of the parts, a little to the right, `TILE_PITCH` down from above, and frames `whole`
/// (the parts, the touches and the tip), so that the tiles of a choice show the same sample with
/// the choice where it is on it, as the user sees the machine.
fn camera(tip: Vec3, tile: bool, whole: (Vec3, Vec3)) -> OrbitCamera {
    let isometric = (1.0_f32 / 3.0_f32.sqrt()).asin().to_degrees();
    let mut camera = OrbitCamera {
        target: tip,
        yaw: 45.0,
        pitch: isometric,
        distance: DISTANCE,
        zoom: 2.0 * HALF_HEIGHT / VIEW,
        projection: Projection::Orthographic,
    };
    if tile {
        (camera.yaw, camera.pitch) = (TILE_YAW, TILE_PITCH);
        camera.fit(whole.0, whole.1, PICTURE[0] / PICTURE[1]);
        camera.distance = DISTANCE;
    }
    camera
}

/// The box around the scene's parts, its touches and its probe's tip: what a tile frames.
fn whole(scene: &StrategyScene) -> (Vec3, Vec3) {
    let corners = scene.parts.iter().flat_map(|part| match *part {
        ScenePart::Box { min, max } | ScenePart::Bore { min, max, .. } => [point(min), point(max)],
        ScenePart::Cylinder { center, radius, bottom, top } => [
            point([center[0] - radius, center[1] - radius, bottom]),
            point([center[0] + radius, center[1] + radius, top]),
        ],
    });
    let points =
        corners.chain(scene.touches.iter().map(|touch| point(touch.point))).chain([point(scene.tip)]);
    let bounds = Aabb::of_points(points).unwrap_or_default();
    (bounds.min, bounds.max)
}

/// The picture's scene in `palette`'s colours, and the camera it is seen from: the parts as
/// machined aluminium with their edges drawn, the probe where it starts, each touch's search as a
/// thin tube in the feed colour to where it touches, hidden where the probe or the parts are in
/// front of it, and a cone in the contact colour on each touch, pointing into the surface it
/// touches. A flow's `tile` frames the whole sample from in front and above; any other picture is
/// seen isometrically with the probe's tip in its middle.
pub(crate) fn picture_scene(
    scene: &StrategyScene,
    probe: &[ToolSolid],
    palette: &Palette,
    tile: bool,
) -> (Scene, OrbitCamera) {
    let mut parts = Builder::default();
    for part in &scene.parts {
        match *part {
            ScenePart::Box { min, max } => add_box(&mut parts, point(min), point(max), false),
            ScenePart::Bore { min, max, center, radius, floor } => add_bore(
                &mut parts,
                point(min),
                point(max),
                [center[0] as f32, center[1] as f32],
                radius as f32,
                floor as f32,
            ),
            ScenePart::Cylinder { center, radius, bottom, top } => add_cylinder(
                &mut parts,
                [center[0] as f32, center[1] as f32],
                radius as f32,
                bottom as f32,
                top as f32,
                true,
            ),
        }
    }
    let tip = point(scene.tip);
    let mut searches = Builder::default();
    for step in &scene.searches {
        add_tube(&mut searches, point(step.start), point(step.end), LINE);
    }
    let mut touches = Builder::default();
    for touch in &scene.touches {
        add_cone(&mut touches, point(touch.point), point(touch.normal).normalize_or(Vec3::Z));
    }

    let matte = |colour: Rgba| Finish::plain(colour, 0.0, 0.6);
    let mut solids = vec![solid(parts.finish(), ALUMINIUM, true)];
    // The probe standing at its start, as the 3D view draws a tool: its model in its own colours,
    // else its flutes in the cut colour and its shaft in the tool's; see-through on a tile.
    for part in probe {
        let (colour, (metallic, roughness)) = match part.part {
            ToolPart::Flutes => (palette.cut, FLUTES),
            ToolPart::Shaft | ToolPart::Model => (palette.tool_shaft, SHAFT),
        };
        solids.push(Solid {
            placement: Mat4::from_translation(tip),
            own_colours: part.part == ToolPart::Model,
            ..solid(
                Arc::clone(&part.mesh),
                Finish {
                    opacity: if tile { TILE_PROBE } else { 1.0 },
                    ..Finish::plain(colour, metallic, roughness)
                },
                false,
            )
        });
    }
    let extras = [(searches, matte(palette.feed)), (touches, matte(palette.contact))];
    for (builder, finish) in extras {
        if !builder.mesh.positions.is_empty() {
            solids.push(solid(builder.finish(), finish, false));
        }
    }

    let camera = camera(tip, tile, whole(scene));
    (Scene { solids: Arc::new(solids), ..Scene::default() }, camera)
}
