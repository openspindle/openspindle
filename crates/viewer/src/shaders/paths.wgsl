// Toolpaths: one instance a move (instance index + the chunk's first move = move index), coloured by its kind, with the
// playback drawn from uniforms: moves still to come faint, the made part of the move under way,
// and the path ahead.

struct PathDraw {
    placement: mat4x4<f32>,
    // Rapid, feed, arc, probe, plunge, retract, link (and a spare); sRGB-encoded, alpha
    // included.
    kind_colour: array<vec4<f32>, 8>,
    ahead_colour: vec4<f32>,
    // Width and the path ahead's (pixels), the coming moves' opacity, the current fraction.
    widths: vec4<f32>,
    // Hidden kinds (a bit mask), revealed (−1: all made), current (−1: none), ahead end.
    play: vec4<i32>,
    // x: 0 the moves, 1 the live pass (two pieces a move); y: the chunk's first move; z: the
    // moves pass's skipped moves, the id pass's number of the toolpath's first move.
    pass_: vec4<u32>,
}

@group(1) @binding(0) var<uniform> draw: PathDraw;

struct In {
    @builtin(instance_index) id: u32,
    @location(0) corner: vec3<f32>,
    @location(1) start: vec3<f32>,
    @location(2) end: vec3<f32>,
    @location(3) kind: u32,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

@vertex
fn vs(v: In) -> Out {
    let id = i32(v.id + draw.pass_.y);
    let k = min(v.kind, 7u);
    let hidden = ((u32(draw.play.x) >> k) & 1u) == 1u;
    let revealed = draw.play.y;
    let current = draw.play.z;
    let fraction = draw.widths.w;
    var from_ = v.start;
    var to = v.end;
    var width = draw.widths.x;
    var colour = draw.kind_colour[k];
    var shown = !hidden;
    if draw.pass_.x == 0u {
        // Moves still to come, while a playback shows, are faint, as those the job skips.
        if revealed >= 0 && (id >= revealed || id < i32(draw.pass_.z)) {
            colour.a *= draw.widths.z;
        }
    } else if v.corner.z < 0.5 {
        // The made part of the move under way, up to the tool.
        shown = shown && id == current && current >= revealed;
        to = mix(v.start, v.end, fraction);
    } else {
        // The path ahead: from the tool to the end of the move under way, then whole moves.
        shown = current >= 0 && id >= current && id < draw.play.w;
        if id == current {
            from_ = mix(v.start, v.end, fraction);
        }
        colour = draw.ahead_colour;
        width = draw.widths.y;
    }
    if !shown || colour.a <= 0.0 {
        return Out(HIDDEN, vec4<f32>(0.0));
    }
    let mvp = frame.view_proj * draw.placement;
    let p = fat_line(mvp * vec4<f32>(from_, 1.0), mvp * vec4<f32>(to, 1.0), v.corner.xy, width);
    return Out(p, colour);
}

@fragment
fn fs(i: Out) -> @location(0) vec4<f32> {
    if i.colour.a <= 0.0 {
        discard;
    }
    return out_srgb(i.colour);
}

// The id pass (picking): each move drawn at least ID_WIDTH pixels wide as its view-wide number
// + 1 (`pass_.z` is the toolpath's first number, `pass_.w` how many moves the view has), hidden
// kinds left out; nothing is faded. Its depth grows with the number, so where moves overlap the
// first one keeps the pixel, as the exact test prefers the first of equally near moves.
const ID_WIDTH: f32 = 3.0;

struct IdOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
}

@vertex
fn vs_id(v: In) -> IdOut {
    let k = min(v.kind, 7u);
    if ((u32(draw.play.x) >> k) & 1u) == 1u {
        return IdOut(HIDDEN, 0u);
    }
    let mvp = frame.view_proj * draw.placement;
    let width = max(draw.widths.x, ID_WIDTH);
    var p = fat_line(mvp * vec4<f32>(v.start, 1.0), mvp * vec4<f32>(v.end, 1.0), v.corner.xy, width);
    let number = draw.pass_.z + v.id + draw.pass_.y;
    p.z = (f32(number) + 0.5) / (f32(draw.pass_.w) + 1.0) * p.w;
    return IdOut(p, number + 1u);
}

@fragment
fn fs_id(i: IdOut) -> @location(0) u32 {
    return i.id;
}
