//! The reference grid's draw (grid.wgsl): which two levels of lines show at the view's zoom and
//! how far they have cross-faded, where the grid fades out, and that it fades away seen from
//! below. Worked out each frame from the
//! camera, so a zoom never rebuilds anything.

use openspindle_mesh::Rgba;
use openspindle_scene::{Grid, OrbitCamera, Palette, Vec2, Vec3};

use crate::Target;
use crate::uniforms::GridDraw;

/// The levels of lines, minor and major spacing in millimetres, from the finest.
const LEVELS: [(f32, f32); 7] =
    [(1.0, 5.0), (2.0, 10.0), (10.0, 50.0), (20.0, 100.0), (100.0, 500.0), (200.0, 1000.0), (1000.0, 5000.0)];
/// Minor lines come no closer than this many points: a level whose minor lines would is
/// cross-faded into the next.
const MIN_MINOR: f32 = 9.0;
/// Line widths in points: minor, major, the axes.
const WIDTHS: [f32; 3] = [0.6, 0.75, 1.0];
/// The grid reaches past its area to the next line this many millimetres apart, from its origin.
const EDGE_STEP: f32 = 10.0;
/// Where the grid starts and ends fading, in half-diagonals of the view from what it looks at.
const FADE: (f32, f32) = (0.9, 2.4);
/// How much farther out than at the target, at most, a perspective view's fade starts.
const MAX_WIDENING: f32 = 4.0;
/// Seen from below, the grid would cover the scene from under the bed: it fades out as the view
/// dips below the plane, from level to this far under it (the eye's height, the sine of the
/// pitch; about 6°).
const BELOW: f32 = 0.1;

/// The grid's draw for a view of `target`'s size; none when the grid is hidden or has no area.
pub(crate) fn draw(grid: &Grid, camera: &OrbitCamera, palette: &Palette, target: Target) -> Option<GridDraw> {
    // 1 from level up, 0 from BELOW under the plane down.
    let above = (camera.back().z / BELOW + 1.0).clamp(0.0, 1.0);
    if !grid.shown || !grid.area.is_valid() || above <= 0.0 {
        return None;
    }
    let ppp = target.pixels_per_point.max(0.25);
    let size = Vec2::from(target.viewport_px.map(|v| v.max(1) as f32)) / ppp;
    let height = grid.area.min.z;
    // Seen at a slant, the lines across the view come closer: part of that goes into the level.
    let forward = -camera.back();
    let slant = (-forward.z).clamp(0.05, 1.0).sqrt();
    let ([fine_minor, fine_major], [coarse_minor, coarse_major], weight) =
        levels(MIN_MINOR * camera.world_per_point(size.y) / slant);

    // What the view's centre looks at on the plane (its target, for a view along the plane).
    let look_at = camera.target;
    let centre = match forward.z < -1e-3 {
        true => look_at + forward * ((height - look_at.z) / forward.z),
        false => look_at,
    };
    let aspect = size.x / size.y.max(1.0);
    // In perspective the view widens with depth: measured as far off as the area's farthest
    // corner, so the fade doesn't eat into what the view shows of it.
    let (min, max) = (grid.area.min, grid.area.max);
    let widening = match camera.perspective() {
        true => {
            let corners = [(min.x, min.y), (min.x, max.y), (max.x, min.y), (max.x, max.y)];
            let farthest = corners
                .into_iter()
                .map(|(x, y)| camera.depth(Vec3::new(x, y, height)))
                .fold(0.0_f32, f32::max);
            (farthest / camera.depth(camera.target).max(1e-3)).clamp(1.0, MAX_WIDENING)
        }
        false => 1.0,
    };
    let half_diagonal = 0.5 * camera.frustum_height() * widening * (1.0 + aspect * aspect).sqrt();

    let toward = forward.truncate().try_normalize().unwrap_or(Vec2::ZERO);
    // Its edges on the 10 mm lines just outside the area, counted from its origin.
    let out = |value: f32, origin: f32, round: fn(f32) -> f32| {
        origin + round((value - origin) / EDGE_STEP) * EDGE_STEP
    };
    let bounds = [
        out(min.x, grid.origin.x, f32::floor),
        out(min.y, grid.origin.y, f32::floor),
        out(max.x, grid.origin.x, f32::ceil),
        out(max.y, grid.origin.y, f32::ceil),
    ];
    let colour = |c: Rgba| c.faded(grid.opacity * above).to_srgb_f32();
    Some(GridDraw {
        origin: [grid.origin.x, grid.origin.y, height, 0.0],
        bounds,
        fade: [centre.x, centre.y, FADE.0 * half_diagonal, FADE.1 * half_diagonal],
        toward: [toward.x, toward.y, 0.0, 0.0],
        spacing: [fine_minor, fine_major, coarse_minor, coarse_major],
        params: [weight, WIDTHS[0] * ppp, WIDTHS[1] * ppp, WIDTHS[2] * ppp],
        minor: colour(palette.grid),
        major: colour(palette.grid_major),
        axis_x: colour(palette.grid_axis_x),
        axis_y: colour(palette.grid_axis_y),
    })
}

/// For minor lines at least `least` millimetres apart: the finer level and the coarser one it
/// cross-fades into, and how far (0 the finer, 1 the coarser). The finer level's minor lines
/// are `least` apart as the fade starts, and the coarser's as it ends.
fn levels(least: f32) -> ([f32; 2], [f32; 2], f32) {
    let level = |(minor, major): (f32, f32)| [minor, major];
    let coarse = LEVELS.iter().position(|&(minor, _)| minor >= least);
    match coarse {
        Some(0) => (level(LEVELS[0]), level(LEVELS[0]), 0.0),
        Some(c) => {
            let (fine, coarse) = (LEVELS[c - 1], LEVELS[c]);
            let along = ((least / fine.0).ln() / (coarse.0 / fine.0).ln()).clamp(0.0, 1.0);
            (level(fine), level(coarse), along * along * (3.0 - 2.0 * along))
        }
        None => {
            let last = LEVELS[LEVELS.len() - 1];
            (level(last), level(last), 0.0)
        }
    }
}
