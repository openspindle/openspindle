// The reference grid, as CAD and CAM programs draw it: a plane under the bed whose lines are
// worked out for each pixel, a pixel wide whatever the zoom, two levels of minor and major lines
// cross-fading as the zoom changes, the X and Y axes over them, all fading out with the distance
// from what the view looks at, and ending at the 10 mm lines just outside what it lies under.
// One triangle over the view; each pixel finds where its ray meets the plane and is depth-tested
// there, from the frame's own projection, so a perspective lens draws it as well as the
// orthographic views.

struct GridDraw {
    // Where the lines are counted from (xy), the plane's height (z).
    origin: vec4<f32>,
    // Where the grid ends: its least X and Y (xy), its greatest (zw), millimetres.
    bounds: vec4<f32>,
    // What the view looks at on the plane (xy); the fade's start and end, millimetres from it (zw).
    fade: vec4<f32>,
    // The way the view looks, along the plane (xy; none from straight above). Nearer than what
    // the view looks at, the grid fades only to the sides: it reaches the view's foot.
    toward: vec4<f32>,
    // The finer level's minor and major spacing (xy), the coarser level's (zw), millimetres.
    spacing: vec4<f32>,
    // The coarser level's weight (x); the minor, major and axis lines' widths in pixels (yzw).
    params: vec4<f32>,
    // sRGB-encoded, alpha how much of them shows.
    minor: vec4<f32>,
    major: vec4<f32>,
    axis_x: vec4<f32>,
    axis_y: vec4<f32>,
}

@group(1) @binding(0) var<uniform> grid: GridDraw;

struct Out {
    @builtin(position) pos: vec4<f32>,
    // The pixel's ray: where it starts at the near plane and ends at the far one, in the scene,
    // homogeneous (they interpolate across the view as they are).
    @location(0) near: vec4<f32>,
    @location(1) far: vec4<f32>,
}

struct Fragment {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    let clip_to_world = invert(frame.view_proj);
    let near = clip_to_world * vec4<f32>(x, y, 0.0, 1.0);
    let far = clip_to_world * vec4<f32>(x, y, 1.0, 1.0);
    return Out(vec4<f32>(x, y, 0.0, 1.0), near, far);
}

// `m`'s inverse (WGSL has none), by its cofactors.
fn invert(m: mat4x4<f32>) -> mat4x4<f32> {
    let a00 = m[0][0]; let a01 = m[0][1]; let a02 = m[0][2]; let a03 = m[0][3];
    let a10 = m[1][0]; let a11 = m[1][1]; let a12 = m[1][2]; let a13 = m[1][3];
    let a20 = m[2][0]; let a21 = m[2][1]; let a22 = m[2][2]; let a23 = m[2][3];
    let a30 = m[3][0]; let a31 = m[3][1]; let a32 = m[3][2]; let a33 = m[3][3];
    let b00 = a00 * a11 - a01 * a10;
    let b01 = a00 * a12 - a02 * a10;
    let b02 = a00 * a13 - a03 * a10;
    let b03 = a01 * a12 - a02 * a11;
    let b04 = a01 * a13 - a03 * a11;
    let b05 = a02 * a13 - a03 * a12;
    let b06 = a20 * a31 - a21 * a30;
    let b07 = a20 * a32 - a22 * a30;
    let b08 = a20 * a33 - a23 * a30;
    let b09 = a21 * a32 - a22 * a31;
    let b10 = a21 * a33 - a23 * a31;
    let b11 = a22 * a33 - a23 * a32;
    let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    let d = 1.0 / select(det, 1e-20, abs(det) < 1e-20);
    return mat4x4<f32>(
        vec4<f32>(a11 * b11 - a12 * b10 + a13 * b09, a02 * b10 - a01 * b11 - a03 * b09,
                  a31 * b05 - a32 * b04 + a33 * b03, a22 * b04 - a21 * b05 - a23 * b03) * d,
        vec4<f32>(a12 * b08 - a10 * b11 - a13 * b07, a00 * b11 - a02 * b08 + a03 * b07,
                  a32 * b02 - a30 * b05 - a33 * b01, a20 * b05 - a22 * b02 + a23 * b01) * d,
        vec4<f32>(a10 * b10 - a11 * b08 + a13 * b06, a01 * b08 - a00 * b10 - a03 * b06,
                  a30 * b04 - a31 * b02 + a33 * b00, a21 * b02 - a20 * b04 - a23 * b00) * d,
        vec4<f32>(a11 * b07 - a10 * b09 - a12 * b06, a00 * b09 - a01 * b07 + a02 * b06,
                  a31 * b01 - a30 * b03 - a32 * b00, a20 * b03 - a21 * b01 + a22 * b00) * d,
    );
}

// How much of a pixel the lines `spacing` apart cover where the plane point is `rel` from the
// origin, for lines `width` pixels wide. Where they come closer than a few pixels on screen (one
// axis at a grazing angle), they fade out rather than shimmer.
fn lines(rel: vec2<f32>, spacing: f32, width: f32) -> f32 {
    let q = rel / spacing;
    let per_pixel = max(fwidth(q), vec2<f32>(1e-6));
    let off = abs(fract(q - 0.5) - 0.5) / per_pixel;
    let w = max(width, 1.0);
    let cover = clamp(vec2<f32>(w * 0.5 + 0.5) - off, vec2<f32>(0.0), vec2<f32>(1.0)) * min(width, 1.0);
    let keep = vec2<f32>(1.0) - smoothstep(vec2<f32>(0.2), vec2<f32>(0.45), per_pixel);
    let c = cover * keep;
    return max(c.x, c.y);
}

// How much of a pixel the line `rel` = 0 (one component) covers, `width` pixels wide.
fn axis(rel: f32, width: f32) -> f32 {
    let off = abs(rel) / max(fwidth(rel), 1e-6);
    return clamp(width * 0.5 + 0.5 - off, 0.0, 1.0);
}

// `top` over `under`, premultiplied.
fn over(top: vec4<f32>, under: vec4<f32>) -> vec4<f32> {
    return top + under * (1.0 - top.a);
}

fn premultiplied(colour: vec4<f32>, cover: f32) -> vec4<f32> {
    let a = colour.a * cover;
    return vec4<f32>(colour.rgb * a, a);
}

// One level's lines: the major over the minor.
fn level(rel: vec2<f32>, minor: f32, major: f32) -> vec4<f32> {
    let minor_lines = premultiplied(grid.minor, lines(rel, minor, grid.params.y));
    let major_lines = premultiplied(grid.major, lines(rel, major, grid.params.z));
    return over(major_lines, minor_lines);
}

@fragment
fn fs(i: Out) -> Fragment {
    let near = i.near.xyz / i.near.w;
    let far = i.far.xyz / i.far.w;
    let rise = far.z - near.z;
    // A ray level with the plane never meets it (only a lens can look level).
    let along = (grid.origin.z - near.z) / select(rise, -1e-6, abs(rise) < 1e-6);
    let at = mix(near, far, along);
    let rel = at.xy - grid.origin.xy;
    // Outside its bounds, nothing; half a pixel's leeway keeps the lines on its edges whole.
    let leeway = fwidth(at.xy) * 0.5;
    let inside = all(at.xy >= grid.bounds.xy - leeway) && all(at.xy <= grid.bounds.zw + leeway);

    let weight = grid.params.x;
    var colour = level(rel, grid.spacing.x, grid.spacing.y) * (1.0 - weight)
        + level(rel, grid.spacing.z, grid.spacing.w) * weight;
    colour = over(premultiplied(grid.axis_x, axis(rel.y, grid.params.w)), colour);
    colour = over(premultiplied(grid.axis_y, axis(rel.x, grid.params.w)), colour);
    let off = at.xy - grid.fade.xy;
    let side = off - grid.toward.xy * min(dot(off, grid.toward.xy), 0.0);
    colour *= 1.0 - smoothstep(grid.fade.z, grid.fade.w, length(side));

    // Nearer than an orthographic view's near plane: at it, as whatever stands on the plane is
    // nearer still and clipped too; behind a lens, nothing. Beyond the far plane: at it, behind
    // everything drawn.
    let orthographic = frame.back.w > 0.5;
    if colour.a <= 0.0 || !inside || (along < 0.0 && !orthographic) {
        discard;
    }
    let clip = frame.view_proj * vec4<f32>(at, 1.0);
    let depth = clamp(clip.z / clip.w, 0.0, 1.0);
    return Fragment(out_srgb(vec4<f32>(colour.rgb / colour.a, colour.a)), depth);
}
