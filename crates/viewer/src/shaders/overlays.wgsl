// The overlays the segments cannot draw, over everything: marks (probe samples and touch-offs
// lying face up, points facing the view), shown against the playback from uniforms, and the next
// touch's glowing dot.

struct OverlayDraw {
    // Marks: the playback's toolpath (−1: none) and position (the move under way, else the
    // revealed count).
    play: vec4<i32>,
    // The glow: its centre (xyz), its half size in millimetres (w).
    centre: vec4<f32>,
    // The glow: the surface's normal (xyz).
    normal: vec4<f32>,
    // The glow: its colour, sRGB-encoded.
    colour: vec4<f32>,
}

@group(1) @binding(0) var<uniform> draw: OverlayDraw;

// The quad's corners, −1…1, two triangles.
fn quad(i: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return corners[i];
}

struct MarkIn {
    @builtin(vertex_index) corner: u32,
    @location(0) centre: vec3<f32>,
    @location(1) radius: f32,
    // Style, shape (0 dot, 1 ring, 2 point), shown (0 always, 1 from, 2 during), toolpath.
    @location(2) info: vec4<u32>,
    // From (or at), until.
    @location(3) window: vec2<u32>,
    @location(4) opacity: f32,
    // A Custom style's own colour, sRGB-encoded.
    @location(5) custom: vec4<f32>,
}

struct MarkOut {
    @builtin(position) pos: vec4<f32>,
    // Where in the mark, in radii from its centre.
    @location(0) at: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) shape: u32,
}

const CUSTOM: u32 = 16u;
// How far a ring reaches, in radii; what the quad spans.
const REACH: f32 = 1.7;

fn shown(info: vec4<u32>, window: vec2<u32>) -> bool {
    let playing = draw.play.x >= 0 && u32(draw.play.x) == info.w;
    let at = draw.play.y;
    if info.z == 1u {
        return !playing || at >= i32(window.x);
    }
    if info.z == 2u {
        return playing && at >= i32(window.x) && at < i32(window.y);
    }
    return true;
}

@vertex
fn vs_mark(v: MarkIn) -> MarkOut {
    let style = min(v.info.x, CUSTOM);
    var colour = select(frame.style_colour[style], v.custom, style == CUSTOM);
    colour.a *= clamp(v.opacity, 0.0, 1.0);
    let c = quad(v.corner) * REACH;
    if !shown(v.info, v.window) || colour.a <= 0.0 {
        return MarkOut(HIDDEN, c, colour, v.info.y);
    }
    if v.info.y == 2u {
        // A point faces the view, its radius in points on screen.
        let at = frame.view_proj * vec4<f32>(v.centre, 1.0);
        if at.w <= 0.0 {
            return MarkOut(HIDDEN, c, colour, v.info.y);
        }
        let across = c * v.radius * frame.ppp * 2.0 / max(frame.viewport, vec2<f32>(1.0));
        return MarkOut(at + vec4<f32>(across * at.w, 0.0, 0.0), c, colour, v.info.y);
    }
    // A dot or a ring lies face up, its radius in millimetres.
    let world = v.centre + vec3<f32>(c * v.radius, 0.0);
    return MarkOut(frame.view_proj * vec4<f32>(world, 1.0), c, colour, v.info.y);
}

@fragment
fn fs_mark(i: MarkOut) -> @location(0) vec4<f32> {
    let r = length(i.at);
    // How much r changes over a pixel; taken before any branch, as derivatives must be.
    let soft = max(fwidth(r), 1e-4);
    if i.shape == 2u {
        if r > 1.0 {
            discard;
        }
        // A white disc in a border of its colour, their edges a pixel soft.
        let white = clamp((0.6 - r) / soft + 0.5, 0.0, 1.0);
        let edge = clamp((1.0 - r) / soft + 0.5, 0.0, 1.0);
        let colour = mix(i.colour.rgb, vec3<f32>(1.0), white);
        return out_srgb(vec4<f32>(colour, i.colour.a * edge));
    }
    var alpha = 0.0;
    if i.shape == 1u {
        alpha = select(0.0, 1.0, r >= 1.3 && r <= 1.7);
    } else if r <= 0.3 {
        alpha = 1.0;
    } else if r <= 1.0 {
        // The border, half as opaque as the dot.
        alpha = 0.5;
    }
    if alpha <= 0.0 {
        discard;
    }
    return out_srgb(vec4<f32>(i.colour.rgb, i.colour.a * alpha));
}

struct GlowOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vs_glow(@builtin(vertex_index) corner: u32) -> GlowOut {
    let n = normalize(draw.normal.xyz);
    // Two directions across the surface.
    let other = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.z) > 0.9);
    let u = normalize(cross(other, n));
    let w = cross(n, u);
    let c = quad(corner);
    let world = draw.centre.xyz + (u * c.x + w * c.y) * draw.centre.w;
    return GlowOut(frame.view_proj * vec4<f32>(world, 1.0), c);
}

// White-hot at its centre, fading into its colour with no edge.
@fragment
fn fs_glow(i: GlowOut) -> @location(0) vec4<f32> {
    let r = length(i.at);
    let dot = exp(-pow(r / 0.3, 2.0));
    let hot = exp(-pow(r / 0.12, 2.0));
    if dot <= 0.002 {
        discard;
    }
    let colour = mix(draw.colour.rgb, vec3<f32>(1.0), hot * 0.85);
    return out_srgb(vec4<f32>(colour, dot));
}
