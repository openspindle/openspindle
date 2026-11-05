// The viewport's background: one triangle over it, at the far plane, writing depth so that
// the view starts from a clear depth even where another view drew this frame. It fades from
// the palette's background at the view's foot to its top colour at the top.

struct Out {
    @builtin(position) pos: vec4<f32>,
    // 0 at the view's foot, 1 at its top.
    @location(0) height: f32,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return Out(vec4<f32>(x, y, 1.0, 1.0), y * 0.5 + 0.5);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    // Mixed in linear light, eased at both ends.
    var colour = linear_to_srgb(background_at(i.height * 2.0 - 1.0));
    // Half a step of noise against the 8-bit target's bands.
    let noise = fract(sin(dot(i.pos.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
    colour += vec3<f32>(noise / 255.0);
    return out_srgb(vec4<f32>(colour, 1.0));
}
