//! A material as the panels show it: its swatch, a sphere lit as the 3D view lights a model (a
//! sky above, a ground below, a key light over the left shoulder), shaded on the CPU with the
//! viewer's metallic-roughness model, its clearcoat and emission; and the Material field's
//! select draws them before each material.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};
use openspindle_ports::Finish;
use openspindle_scene::Vec3;

use crate::theme::{self, stroke};

/// Rings and segments of a swatch's sphere.
const RINGS: usize = 14;
const SEGMENTS: usize = 40;
/// Where the key light is (towards it, view space: X right, Y up, Z towards the eye), its
/// strength, and the sky's and the ground's brightness.
const KEY: Vec3 = Vec3::new(-0.45, 0.55, 0.7);
const KEY_LIGHT: f32 = 2.6;
const SKY: f32 = 0.9;
const GROUND: f32 = 0.12;
const PI: f32 = std::f32::consts::PI;

/// An sRGB byte as linear light.
fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    }
}

fn linear_rgb(colour: openspindle_ports::Rgb) -> Vec3 {
    let [r, g, b] = colour.0;
    Vec3::new(linear(r), linear(g), linear(b))
}

/// Schlick's Fresnel with roughness, as the viewer's.
fn fresnel(f0: Vec3, cos_theta: f32, roughness: f32) -> Vec3 {
    f0 + (Vec3::splat(1.0 - roughness).max(f0) - f0) * (1.0 - cos_theta).clamp(0.0, 1.0).powi(5)
}

/// A dielectric's or a metal's response to the key light and its surroundings, as `shade`
/// in solids.wgsl takes it: its reflected share, and its specular light.
fn specular(n: Vec3, v: Vec3, f0: Vec3, roughness: f32) -> (Vec3, Vec3) {
    let roughness = roughness.clamp(0.04, 1.0);
    let n_dot_v = n.dot(v).max(0.001);
    let reflected = fresnel(f0, n_dot_v, roughness);
    // The surroundings seen along the reflection: ground, horizon, sky; softer the rougher.
    let r = (2.0 * n.dot(v) * n - v).normalize_or_zero();
    let soft = 0.08 + roughness * 0.9;
    let t = ((r.y + soft) / (2.0 * soft)).clamp(0.0, 1.0);
    let sky = t * t * (3.0 - 2.0 * t);
    let surroundings = GROUND + (SKY - GROUND) * sky;
    // The key light: GGX distribution, Smith-Schlick geometry.
    let l = KEY.normalize();
    let h = (l + v).normalize();
    let n_dot_l = n.dot(l).max(0.001);
    let n_dot_h = n.dot(h).max(0.001);
    let alpha = roughness * roughness;
    let alpha2 = alpha * alpha;
    let d = (n_dot_h * alpha2 - n_dot_h) * n_dot_h + 1.0;
    let distribution = alpha2 / (PI * d * d);
    let k = 0.125 * (roughness + 1.0) * (roughness + 1.0);
    let geometry = n_dot_v * n_dot_l / ((n_dot_v * (1.0 - k) + k) * (n_dot_l * (1.0 - k) + k));
    let key = fresnel(f0, n.dot(h).max(0.0), roughness) * distribution * geometry / (4.0 * n_dot_v);
    let lit = n.dot(l) > 0.0;
    let key = if lit { key * KEY_LIGHT } else { Vec3::ZERO };
    (reflected, reflected * surroundings + key)
}

/// How a point of the sphere facing `n` looks in `finish` (linear light, before tone mapping).
fn shade(n: Vec3, finish: &Finish) -> Vec3 {
    let v = Vec3::Z;
    let albedo = linear_rgb(finish.color);
    let metallic = finish.metalness.clamp(0.0, 1.0);
    let f0 = Vec3::splat(0.04).lerp(albedo, metallic);
    let (reflected, mut colour) = specular(n, v, f0, finish.roughness);
    let hemisphere = GROUND + (SKY - GROUND) * (n.y * 0.5 + 0.5);
    let key = n.dot(KEY.normalize()).max(0.0) * KEY_LIGHT / PI;
    colour += albedo * (1.0 - metallic) * (Vec3::ONE - reflected) * (hemisphere + key);
    let coat = finish.clearcoat.clamp(0.0, 1.0);
    if coat > 0.0 {
        let (share, layer) = specular(n, v, Vec3::splat(0.04), finish.clearcoat_roughness);
        colour = colour * (1.0 - share.x * coat) + layer * coat;
    }
    colour + linear_rgb(finish.emission)
}

/// Tone mapped (Reinhard on the brightest channel) and as a colour of `opacity`.
fn colour_of(light: Vec3, opacity: f32) -> Color32 {
    let peak = light.max_element();
    let light = match peak > 0.8 {
        true => light * ((0.8 + (peak - 0.8) / (1.0 + (peak - 0.8) / 0.2)) / peak),
        false => light,
    };
    let light = light.clamp(Vec3::ZERO, Vec3::ONE);
    egui::Rgba::from_rgba_unmultiplied(light.x, light.y, light.z, opacity.clamp(0.0, 1.0)).into()
}

/// Paints `finish`'s swatch filling `rect`'s square: a checkerboard behind one that is not
/// opaque, the sphere shaded over it, and a hairline round it.
pub fn paint_material_swatch(painter: &Painter, rect: Rect, finish: &Finish) {
    let t = theme::tokens(painter.ctx());
    let radius = rect.width().min(rect.height()) / 2.0;
    let centre = rect.center();
    if finish.opacity < 1.0 {
        painter.circle_filled(centre, radius, t.background);
        let half = Rect::from_center_size(centre, Vec2::splat(radius * 2.0));
        let cell = (radius / 2.0).max(2.0);
        let clip = painter.with_clip_rect(half.intersect(painter.clip_rect()));
        let cells = (2.0 * radius / cell).ceil() as usize;
        for row in 0..cells {
            for column in (row % 2..cells).step_by(2) {
                let min = half.min + Vec2::new(column as f32 * cell, row as f32 * cell);
                let square = Rect::from_min_size(min, Vec2::splat(cell));
                if square.center().distance(centre) < radius {
                    clip.rect_filled(square, 0.0, t.muted);
                }
            }
        }
    }
    let point = |ring: usize, segment: usize| {
        let r = ring as f32 / RINGS as f32;
        let angle = segment as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let (x, y) = (r * angle.cos(), r * angle.sin());
        let n = Vec3::new(x, y, (1.0 - x * x - y * y).max(0.0).sqrt());
        let pos = Pos2::new(centre.x + x * radius, centre.y - y * radius);
        Vertex { pos, uv: WHITE_UV, color: colour_of(shade(n, finish), finish.opacity) }
    };
    let mut mesh = Mesh::default();
    mesh.vertices.push(point(0, 0));
    for ring in 1..=RINGS {
        for segment in 0..SEGMENTS {
            mesh.vertices.push(point(ring, segment));
        }
    }
    let index = |ring: usize, segment: usize| match ring {
        0 => 0,
        ring => (1 + (ring - 1) * SEGMENTS + segment % SEGMENTS) as u32,
    };
    for ring in 0..RINGS {
        for segment in 0..SEGMENTS {
            let (a, b) = (index(ring, segment), index(ring, segment + 1));
            let (c, d) = (index(ring + 1, segment), index(ring + 1, segment + 1));
            match ring {
                0 => mesh.add_triangle(a, c, d),
                _ => {
                    mesh.add_triangle(a, c, d);
                    mesh.add_triangle(a, d, b);
                }
            }
        }
    }
    painter.add(mesh);
    painter.circle_stroke(centre, radius, Stroke::new(stroke::BORDER, t.border));
}
