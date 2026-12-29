//! Probing overlays: each probe grid's dashed outline, its samples, faint
//! all along and drawn as playback reaches them, the ring on the sample probing now, and where
//! touch-offs touch, lifted over the surface with the toolpath.

use glam::{Mat4, Vec3};
use openspindle_ports::{ItemRef, ProbePreview, SetupId, SetupOutline};
use openspindle_scene::{LineStyle, Mark, MarkShape, Segment, Shown};

use super::convert::dashed;
use super::{OverlayInput, paths_hidden};

/// A touch-off's marker, and the widest a sample's is, mm.
const MARKER_RADIUS: f32 = 2.0;
/// Samples of dense grids shrink to at most this share of their spacing in radius.
const SAMPLE_SPACING_SHARE: f32 = 0.3;
/// The faint markers of every sample, and the grid's outline, at these opacities.
const ALL_SAMPLES_OPACITY: f32 = 0.24;
/// A setup other than the active one draws its grids at this strength.
const INACTIVE_STRENGTH: f32 = 0.5;
/// The outline's dashes and gaps, millimetres.
const DASH: f32 = 2.0;
const DASH_GAP: f32 = 1.0;

/// The previews of `setup`'s shown operations, with where its paths are placed in the scene.
fn shown<'a>(
    input: &'a OverlayInput<'_>,
    plate: &'a SetupOutline,
) -> impl Iterator<Item = &'a ProbePreview> + 'a {
    let previews = input.paths.get(&plate.id).map(|cache| &cache.data.probing[..]).unwrap_or_default();
    let sources = input.sources;
    previews.iter().filter(move |preview| {
        sources.hides_nothing()
            || !sources
                .hidden(&ItemRef::Operation { setup: plate.id.clone(), operation: preview.operation.clone() })
    })
}

/// A work coordinate of a setup's previews in the scene: where its paths are drawn.
fn point(at: Mat4, p: [f64; 3]) -> Vec3 {
    at.transform_point3(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
}

/// The box of a grid's samples: its outline.
fn extent(preview: &ProbePreview) -> Option<([f64; 3], [f64; 3])> {
    let first = *preview.grid.first()?;
    Some(preview.grid.iter().fold((first, first), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2]], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2]])
    }))
}

/// Adds each grid's dashed outline.
pub(super) fn push(input: &OverlayInput<'_>, out: &mut Vec<Segment>) {
    for (plate, layout) in input.outline.setups.iter().zip(input.layout) {
        if paths_hidden(plate, input.sources) {
            continue;
        }
        let at = layout.lifted();
        for preview in shown(input, plate) {
            let Some((lo, hi)) = extent(preview) else { continue };
            let z = lo[2];
            let corners = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]], [lo[0], lo[1]]]
                .map(|[x, y]| point(at, [x, y, z]));
            dashed(&corners, DASH, DASH_GAP, LineStyle::Sample, out);
        }
    }
}

/// A grid's samples' radius: a touch-off marker's, or narrower where the grid is too dense.
fn sample_radius(preview: &ProbePreview) -> f32 {
    let Some((lo, hi)) = extent(preview) else { return MARKER_RADIUS };
    let spacing = |size: f64, points: u32| {
        if points > 1 { (size / f64::from(points - 1)) as f32 } else { f32::INFINITY }
    };
    let spacing = spacing(hi[0] - lo[0], preview.columns).min(spacing(hi[1] - lo[1], preview.rows));
    MARKER_RADIUS.min(spacing * SAMPLE_SPACING_SHARE)
}

/// Adds every grid's and touch-off's markers. `toolpath` gives a setup's index in the scene's
/// toolpaths, whose playback reveals its samples.
pub(super) fn marks(
    input: &OverlayInput<'_>,
    active: Option<&SetupId>,
    toolpath: impl Fn(&SetupId) -> Option<usize>,
    out: &mut Vec<Mark>,
) {
    for (plate, layout) in input.outline.setups.iter().zip(input.layout) {
        if paths_hidden(plate, input.sources) {
            continue;
        }
        let at = layout.lifted();
        let strength = if active == Some(&plate.id) { 1.0 } else { INACTIVE_STRENGTH };
        let index = toolpath(&plate.id);
        for preview in shown(input, plate) {
            let radius = sample_radius(preview);
            let (dot, ring) = (MarkShape::Dot { radius }, MarkShape::Ring { radius });
            let mark = |p: [f64; 3], shape, opacity, shown| Mark {
                centre: point(at, p),
                shape,
                style: LineStyle::Sample,
                opacity,
                shown,
            };
            for &p in &preview.grid {
                out.push(mark(p, dot, ALL_SAMPLES_OPACITY * strength, Shown::Always));
            }
            for (k, &p) in preview.grid.iter().enumerate() {
                let start = preview.sample_moves.get(k).copied().unwrap_or(u32::MAX);
                let revealed = match index {
                    Some(toolpath) if start != u32::MAX => Shown::From { toolpath, at: start },
                    _ => Shown::Always,
                };
                out.push(mark(p, dot, strength, revealed));
                // The ring on the sample probing now, until the next one starts.
                if let Some(toolpath) = index.filter(|_| start != u32::MAX) {
                    let until = preview.sample_moves.get(k + 1).copied().unwrap_or(start.saturating_add(2));
                    let during = Shown::During { toolpath, from: start, until: until.max(start + 1) };
                    out.push(mark(p, ring, 1.0, during));
                }
            }
            for touch in &preview.touches {
                out.push(Mark {
                    centre: point(at, touch.to),
                    shape: MarkShape::Dot { radius: MARKER_RADIUS },
                    style: LineStyle::Contact,
                    opacity: strength,
                    shown: Shown::Always,
                });
            }
        }
    }
}
