// What every viewer shader shares: the view's frame uniform and the colour output.

struct Frame {
    // World to clip, wgpu's depth range (0–1).
    view_proj: mat4x4<f32>,
    // The eye's position (xyz).
    eye: vec4<f32>,
    // Towards the eye (xyz) wherever one looks from, when w is 1 (an orthographic view).
    back: vec4<f32>,
    // The viewport in pixels, pixels per point, the edges' depth bias (clip units).
    viewport: vec2<f32>,
    ppp: f32,
    edge_bias: f32,
    // sRGB-encoded: at the view's foot and top.
    background: vec4<f32>,
    background_top: vec4<f32>,
    // A pick id: low word, high word, whether there is one.
    hover: vec4<u32>,
    highlight: vec4<u32>,
    // Linear light × intensity: the sky (light from above) and the ground (from below); the
    // lights' directions are towards them.
    sky: vec4<f32>,
    ground: vec4<f32>,
    key_dir: vec4<f32>,
    key_colour: vec4<f32>,
    fill_dir: vec4<f32>,
    fill_colour: vec4<f32>,
    // Line styles: sRGB-encoded colours, widths in points (four a vector).
    style_colour: array<vec4<f32>, 17>,
    style_width: array<vec4<f32>, 5>,
    // The key lights, one-sided rectangles facing the scene's centre: each one's centre in the
    // scene (xyz) and its projected solid angle seen from the scene's centre (w); its half-width
    // and half-height axes (xyz, millimetres); its linear light × intensity (rgb), and whether it
    // is on (w 1).
    key_pos: array<vec4<f32>, 3>,
    key_width: array<vec4<f32>, 3>,
    key_height: array<vec4<f32>, 3>,
    key_light: array<vec4<f32>, 3>,
    // How lit solids are shaded: the share of the fill's specular, how strongly the sky and the
    // ground are reflected, the exposure, and whether to tone map (w 1).
    shading: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;

// From `p` (in the scene) towards the eye.
fn towards_eye(p: vec3<f32>) -> vec3<f32> {
    if frame.back.w > 0.5 {
        return frame.back.xyz;
    }
    return normalize(frame.eye.xyz - p);
}

// Whether the shader encodes sRGB itself: egui-wgpu's target is not an sRGB format, so what is
// written shows as it is. False for an sRGB target, which encodes on write.
override ENCODE_SRGB: bool = true;

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c < vec3<f32>(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// A colour given sRGB-encoded (a palette's bytes), as the target takes it.
fn out_srgb(c: vec4<f32>) -> vec4<f32> {
    if ENCODE_SRGB {
        return c;
    }
    return vec4<f32>(srgb_to_linear(c.rgb), c.a);
}

// A colour in linear light, as the target takes it.
fn out_linear(c: vec4<f32>) -> vec4<f32> {
    if ENCODE_SRGB {
        return vec4<f32>(linear_to_srgb(c.rgb), c.a);
    }
    return c;
}

// The view's background (background.wgsl's gradient) in linear light, where the view's y in
// normalised device coordinates is `ndc_y` (−1 at its foot, 1 at its top).
fn background_at(ndc_y: f32) -> vec3<f32> {
    let t = smoothstep(0.0, 1.0, clamp(ndc_y * 0.5 + 0.5, 0.0, 1.0));
    return mix(srgb_to_linear(frame.background.rgb), srgb_to_linear(frame.background_top.rgb), t);
}

// The clip position of one corner of a segment `width` pixels wide whatever its depth: x is
// the end (0 start, 1 end), y the side (−½ … ½ of the width). Ends behind the eye are moved
// in front of it, so a segment through the near plane still draws.
fn fat_line(a_clip: vec4<f32>, b_clip: vec4<f32>, corner: vec2<f32>, width: f32) -> vec4<f32> {
    var a = a_clip;
    var b = b_clip;
    let near = 1e-4;
    if a.w < near {
        a = mix(a, b, (near - a.w) / (b.w - a.w));
    }
    if b.w < near {
        b = mix(b, a, (near - b.w) / (a.w - b.w));
    }
    let half_px = frame.viewport * 0.5;
    let sa = a.xy / a.w * half_px;
    let sb = b.xy / b.w * half_px;
    var dir = vec2<f32>(1.0, 0.0);
    if length(sb - sa) > 1e-5 {
        dir = normalize(sb - sa);
    }
    let normal = vec2<f32>(-dir.y, dir.x);
    let p = select(b, a, corner.x < 0.5);
    let offset = (normal * corner.y + dir * (corner.x * 2.0 - 1.0) * 0.5) * width;
    return vec4<f32>(p.xy + offset / half_px * p.w, p.zw);
}

// Off screen: a vertex whose primitive is not drawn.
const HIDDEN: vec4<f32> = vec4<f32>(2.0, 2.0, 2.0, 1.0);
