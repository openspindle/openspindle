// Line segments a fixed number of points wide (the grid, overlays, the solids' edges): one
// instance a segment, coloured and sized by its style from the frame uniform.

struct LineDraw {
    model: mat4x4<f32>,
    // x: depth bias towards the eye, clip units.
    params: vec4<f32>,
}

@group(1) @binding(0) var<uniform> draw: LineDraw;

struct In {
    @location(0) corner: vec3<f32>,
    @location(1) start: vec3<f32>,
    @location(2) end: vec3<f32>,
    // A Custom style's own colour, sRGB-encoded.
    @location(3) custom: vec4<f32>,
    // Style, pick id low and high words, whether it has a pick id.
    @location(4) info: vec4<u32>,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

const CUSTOM: u32 = 16u;

@vertex
fn vs(v: In) -> Out {
    let style = min(v.info.x, CUSTOM);
    let picked = v.info.w == 1u;
    let hovered = picked && frame.hover.z == 1u && all(v.info.yz == frame.hover.xy);
    let highlighted = picked && frame.highlight.z == 1u && all(v.info.yz == frame.highlight.xy);
    // At least a pixel; hovered or highlighted, 1.6 times as wide and at least a pixel wider.
    var width = max(frame.style_width[style / 4u][style % 4u] * frame.ppp, 1.0);
    if hovered || highlighted {
        width = max(width * 1.6, width + 1.0);
    }
    let mvp = frame.view_proj * draw.model;
    var p = fat_line(mvp * vec4<f32>(v.start, 1.0), mvp * vec4<f32>(v.end, 1.0), v.corner.xy, width);
    p.z -= draw.params.x * p.w;
    return Out(p, select(frame.style_colour[style], v.custom, style == CUSTOM));
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    if i.colour.a <= 0.0 {
        discard;
    }
    return out_srgb(i.colour);
}
