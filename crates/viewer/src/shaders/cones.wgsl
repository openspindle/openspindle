// The toolpaths' entry, exit and touch cones: one unit cone mesh (its tip at the origin, its
// base a point above), an instance a cone, the same size on screen wherever it is and whatever
// the camera. An entry cone points down at its point; an exit cone stands on it, pointing up; a
// touch cone points at where a probe touches, along its search.

struct ConeDraw {
    placement: mat4x4<f32>,
    // sRGB-encoded, the toolpath's opacity in alpha.
    entry: vec4<f32>,
    exit: vec4<f32>,
    touch: vec4<f32>,
    // x: the cone's height in pixels.
    size: vec4<f32>,
}

@group(1) @binding(0) var<uniform> draw: ConeDraw;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) at: vec3<f32>,
    // 0 entry, 1 exit, 2 touch.
    @location(3) kind: u32,
    // A touch's way along its search (unit).
    @location(4) towards: vec3<f32>,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs(v: In) -> Out {
    var local = v.position;
    var normal = v.normal;
    var colour = draw.entry;
    if v.kind == 1u {
        // Half a turn about Y: the base on the point, the tip a height above.
        local.z = 1.0 - local.z;
        local.x = -local.x;
        normal.z = -normal.z;
        normal.x = -normal.x;
        colour = draw.exit;
    }
    if v.kind == 2u {
        // Its base back along the search: the mesh's up turned to point away from `towards`.
        let w = -normalize(v.towards);
        var a = vec3<f32>(0.0, 0.0, 1.0);
        if abs(w.z) > 0.9 {
            a = vec3<f32>(1.0, 0.0, 0.0);
        }
        let u = normalize(cross(a, w));
        let n = cross(w, u);
        local = u * local.x + n * local.y + w * local.z;
        normal = u * normal.x + n * normal.y + w * normal.z;
        colour = draw.touch;
    }
    let at = (draw.placement * vec4<f32>(v.at, 1.0)).xyz;
    let centre = frame.view_proj * vec4<f32>(at, 1.0);
    // Millimetres a pixel covers there: clip w over the projection's scale of world Y onto the
    // viewport's height (the view's rotation keeps that row's length).
    let row = vec3<f32>(frame.view_proj[0].y, frame.view_proj[1].y, frame.view_proj[2].y);
    let mm_per_px = centre.w / max(length(row) * frame.viewport.y * 0.5, 1e-6);
    let world = at + local * draw.size.x * mm_per_px;
    return Out(frame.view_proj * vec4<f32>(world, 1.0), colour, normal);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    // Lit by the key light just enough to read as a cone, staying as light as the moves.
    let n = normalize(i.normal);
    let light = max(dot(n, normalize(frame.key_dir.xyz)), 0.0);
    let shade = 0.82 + 0.18 * light;
    return out_srgb(vec4<f32>(i.colour.rgb * shade, i.colour.a));
}
