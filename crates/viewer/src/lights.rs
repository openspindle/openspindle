//! The key lights and the fill: where a view puts them, their colours, and the finishes' metal
//! offsets.

use openspindle_mesh::{Aabb, Rgba};
use openspindle_scene::{LightRig, LineStyle, Scene, Segment, Solid, Vec3};

use crate::lines::LineInstance;
use crate::uniforms::FrameUniform;
use crate::{FILL, METAL, RenderInput};

/// A key light where the view puts it: the way to it from the scene's centre, its centre, and
/// its half width and half height.
struct KeyPlace {
    pub(crate) key: Vec3,
    pub(crate) at: Vec3,
    half_width: Vec3,
    half_height: Vec3,
}

/// The key lights of `input`'s rig for a view whose right, up and back (towards the viewer) are
/// these: each a rectangle at its place, facing the scene's centre, its width at right angles to
/// the view's up and to that facing (the view's right where they are parallel), its height
/// upright.
fn key_places(input: &RenderInput<'_>, right: Vec3, up: Vec3, back: Vec3) -> [KeyPlace; 3] {
    let towards = |[r, u, b]: [f32; 3]| (right * r + up * u + back * b).normalize_or(back);
    let (centre, radius) = light_anchor(input.scene);
    input.look.rig.keys.map(|light| {
        let (around, up_angle) = (light.around.to_radians(), light.up.to_radians());
        let key = towards([around.sin() * up_angle.cos(), up_angle.sin(), around.cos() * up_angle.cos()]);
        let at = centre + key * radius * light.distance.max(1.01);
        let width = up.cross(key);
        let width = if width.length() < 1e-3 { right } else { width.normalize() };
        // Either way round is the same rectangle: height × width faces the centre (−key), as
        // solids.wgsl takes it.
        let height = key.cross(width).normalize_or(up);
        let height = if height.cross(width).dot(key) > 0.0 { -height } else { height };
        KeyPlace {
            key,
            at,
            half_width: width * radius * light.width.max(0.0) * 0.5,
            half_height: height * radius * light.height.max(0.0) * 0.5,
        }
    })
}

/// The outlines of `input`'s key lights that are on, in `colour`, where this frame's view puts
/// them.
pub(crate) fn light_outlines(input: &RenderInput<'_>, colour: Rgba) -> Vec<LineInstance> {
    let (right, up) = input.camera.axes();
    let places = key_places(input, right, up, input.camera.back());
    input
        .look
        .rig
        .keys
        .iter()
        .zip(places)
        .filter(|(light, _)| light.on)
        .flat_map(|(_, place)| {
            let corner = |w: f32, h: f32| place.at + place.half_width * w + place.half_height * h;
            let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
            (0..4).map(move |i| {
                LineInstance::overlay(&Segment {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                    style: LineStyle::Custom(colour),
                    pick: None,
                })
            })
        })
        .collect()
}

/// A light's colour (hex sRGB) × `intensity`, in linear light.
pub(crate) fn light(colour: u32, intensity: f32) -> [f32; 4] {
    let [r, g, b, _] = Rgba::hex(colour).to_linear_f32();
    [r * intensity, g * intensity, b * intensity, 0.0]
}

/// A light of `kelvin`'s colour × `intensity`, in linear light, its luminance `intensity` (Tanner
/// Helland's fit of the black body's colour).
pub(crate) fn kelvin(kelvin: f32, intensity: f32) -> [f32; 4] {
    let t = kelvin.clamp(1000.0, 40000.0) / 100.0;
    let red = if t <= 66.0 { 255.0 } else { 329.698_73 * (t - 60.0).powf(-0.133_204_76) };
    let green =
        if t <= 66.0 { 99.470_8 * t.ln() - 161.119_57 } else { 288.122_17 * (t - 60.0).powf(-0.075_514_85) };
    let blue = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_73 * (t - 10.0).ln() - 305.044_8
    };
    let byte = |v: f32| v.clamp(0.0, 255.0).round() as u8;
    let [r, g, b, _] = Rgba::opaque(byte(red), byte(green), byte(blue)).to_linear_f32();
    let scale = intensity / (0.2126 * r + 0.7152 * g + 0.0722 * b).max(1e-3);
    [r * scale, g * scale, b * scale, 0.0]
}

/// A finish's metallic and roughness with the rig's metal offsets, if it is metal.
pub(crate) fn metal_offsets(metallic: f32, roughness: f32, rig: &LightRig) -> (f32, f32) {
    match metallic >= METAL {
        true => (
            (metallic + rig.metal_metallic).clamp(0.0, 1.0),
            (roughness + rig.metal_roughness).clamp(0.0, 1.0),
        ),
        false => (metallic, roughness),
    }
}

/// The scene's centre and radius the key lights are placed by: its solids' bounds, else the
/// grid's area.
fn light_anchor(scene: &Scene) -> (Vec3, f32) {
    let solids = scene.solids.iter().map(Solid::bounds).filter(Aabb::is_valid).reduce(Aabb::union);
    let grid = scene.grid.area.is_valid().then_some(scene.grid.area);
    match solids.or(grid) {
        Some(bounds) => (bounds.centre(), (bounds.size().length() * 0.5).max(1.0)),
        None => (Vec3::ZERO, 100.0),
    }
}

/// Points the fill and places the key lights (`key_places`) for a view of `input`'s scene whose
/// right, up and back (towards the viewer) are these. The cones are lit from key 1's centre.
pub(crate) fn turn_lights(
    frame: &mut FrameUniform,
    input: &RenderInput<'_>,
    right: Vec3,
    up: Vec3,
    back: Vec3,
) {
    let rig = &input.look.rig;
    let towards = |[r, u, b]: [f32; 3]| (right * r + up * u + back * b).normalize_or(back);
    let (centre, _) = light_anchor(input.scene);
    let places = key_places(input, right, up, back);
    for (k, (light, place)) in rig.keys.iter().zip(places).enumerate() {
        let KeyPlace { key, at, half_width, half_height } = place;
        if k == 0 {
            frame.key_dir = key.extend(0.0).to_array();
        }
        let solid_angle = projected_solid_angle(at - centre, half_width, half_height, key);
        let [r, g, b, _] = kelvin(light.temperature, light.intensity);
        let on = if light.on { 1.0 } else { 0.0 };
        let slot = |slots: &mut [[f32; 4]; 3], value: [f32; 4]| {
            if let Some(slot) = slots.get_mut(k) {
                *slot = value;
            }
        };
        slot(&mut frame.key_pos, at.extend(solid_angle).to_array());
        slot(&mut frame.key_width, half_width.extend(0.0).to_array());
        slot(&mut frame.key_height, half_height.extend(0.0).to_array());
        slot(&mut frame.key_light, [r, g, b, on]);
    }
    frame.fill_dir = towards(FILL.0).extend(0.0).to_array();
}

/// The projected solid angle of the rectangle centred `centre` away (half-axes `half_width` and
/// `half_height`) seen from a face whose normal is `normal` (Lambert's polygon formula, as
/// solids.wgsl's): what a face there facing the light takes from it, at least a tiny one.
fn projected_solid_angle(centre: Vec3, half_width: Vec3, half_height: Vec3, normal: Vec3) -> f32 {
    let corners = [
        centre - half_width - half_height,
        centre + half_width - half_height,
        centre + half_width + half_height,
        centre - half_width + half_height,
    ]
    .map(|c| c.normalize_or_zero());
    let mut sum = Vec3::ZERO;
    for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let cross = a.cross(b);
        let sin = cross.length();
        if sin > 1e-7 {
            sum += cross / sin * a.dot(b).clamp(-1.0, 1.0).acos();
        }
    }
    (0.5 * sum.dot(normal)).abs().max(1e-6)
}
