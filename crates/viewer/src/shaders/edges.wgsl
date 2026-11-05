// The solids' edges in the edges style, a fixed number of points wide in the palette's edge
// colour, by kind (edges.rs): drawn always (creases and open edges), where a face of theirs is
// towards the eye (a box's), or where they are on the outline (smooth edges: one face towards
// the eye, the other away), tested each frame. A draw may give its own colour and width (a
// selected solid's outline), and dim them towards the view's background.

struct EdgeDraw {
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    // x: depth bias towards the eye, clip units; y: how far towards the view's background they
    // are drawn; z: how much of their opacity is taken away; w: their width in points, 0 for the
    // style's.
    params: vec4<f32>,
    // sRGB-encoded; alpha 0 for the style's colour.
    colour: vec4<f32>,
}

@group(1) @binding(0) var<uniform> draw: EdgeDraw;

struct In {
    @location(0) corner: vec3<f32>,
    @location(1) start: vec3<f32>,
    @location(2) end: vec3<f32>,
    // Its two faces' normals (unused for an edge drawn always).
    @location(3) normal_a: vec3<f32>,
    @location(4) normal_b: vec3<f32>,
    @location(5) kind: u32,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    // The clip position's y and w, for the background behind it.
    @location(0) clip: vec2<f32>,
}

// The edge style's slot in the frame's line styles (lines.rs).
const EDGE: u32 = 15u;
const FRONT: u32 = 1u;
const OUTLINE: u32 = 2u;

@vertex
fn vs(v: In) -> Out {
    let start = draw.model * vec4<f32>(v.start, 1.0);
    let end = draw.model * vec4<f32>(v.end, 1.0);
    if v.kind == FRONT || v.kind == OUTLINE {
        let towards = towards_eye((start.xyz + end.xyz) * 0.5);
        let a = dot((draw.normal_matrix * vec4<f32>(v.normal_a, 0.0)).xyz, towards);
        let b = dot((draw.normal_matrix * vec4<f32>(v.normal_b, 0.0)).xyz, towards);
        let shown = select(a * b <= 0.0, max(a, b) > 0.0, v.kind == FRONT);
        if !shown {
            return Out(HIDDEN, HIDDEN.yw);
        }
    }
    let points = select(frame.style_width[EDGE / 4u][EDGE % 4u], draw.params.w, draw.params.w > 0.0);
    let width = max(points * frame.ppp, 1.0);
    var p = fat_line(frame.view_proj * start, frame.view_proj * end, v.corner.xy, width);
    p.z -= draw.params.x * p.w;
    return Out(p, p.yw);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    var colour = select(frame.style_colour[EDGE], draw.colour, draw.colour.a > 0.0);
    colour.a *= 1.0 - draw.params.z;
    if colour.a <= 0.0 {
        discard;
    }
    if draw.params.y > 0.0 {
        let dimmed = mix(srgb_to_linear(colour.rgb), background_at(i.clip.x / i.clip.y), draw.params.y);
        colour = vec4<f32>(linear_to_srgb(dimmed), colour.a);
    }
    return out_srgb(colour);
}
