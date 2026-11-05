// Solids lit as a studio lights a model: a sky above and a ground below, the same two
// reflected by shiny and metal surfaces, up to three key lights (one-sided rectangles, softboxes
// at positions that turn with the view; the main one over the viewer's left shoulder) and a
// cool, mostly diffuse fill from the right, physically based, then tone mapped (Khronos PBR
// Neutral).
//
// The lights' shading is a port of three-d 0.19's PhysicalMaterial with the Cook-Torrance model
// (GGX distribution, Smith-Schlick-GGX geometry, Schlick Fresnel with F0 mixed from 0.04,
// Lambert diffuse; src/renderer/light/shaders/light_shared.frag, ambient_light.rs,
// directional_light.rs, material/shaders/physical_material.frag), with the geometry term's k
// for direct light. three-d is MIT licensed, copyright (c) 2018 Asger Nyman Christiansen.
// The rectangles' diffuse is Lambert's polygon irradiance; their specular the representative
// point with Karis's normalisation ("Real Shading in Unreal Engine 4", SIGGRAPH 2013; Drobot,
// "Physically based area lights", GPU Pro 5, 2014).

struct SolidDraw {
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    // Linear light, alpha straight.
    albedo: vec4<f32>,
    // Metallic, roughness, how far it is drawn towards the view's background (dimmed), and 1
    // when its vertices' own colours are drawn instead of `albedo`'s.
    params: vec4<f32>,
    // What the own colours are tinted towards (linear), and how far.
    tint: vec4<f32>,
    // The clear layer over it: how strong and how rough.
    coat: vec4<f32>,
    // The light it gives off (linear).
    emission: vec4<f32>,
}

@group(1) @binding(0) var<uniform> draw: SolidDraw;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // Its part's own colour (linear), alpha 0 for none.
    @location(2) colour: vec4<f32>,
}

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // Its clip position's y and w, for the background behind it.
    @location(2) clip: vec2<f32>,
}

struct SolidOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) clip: vec2<f32>,
    @location(3) colour: vec4<f32>,
}

@vertex
fn vs(v: In) -> SolidOut {
    let world = draw.model * vec4<f32>(v.position, 1.0);
    let normal = normalize((draw.normal_matrix * vec4<f32>(v.normal, 0.0)).xyz);
    let clip = frame.view_proj * world;
    return SolidOut(clip, world.xyz, normal, clip.yw, v.colour);
}

const PI: f32 = 3.14159265359;

fn fresnel_schlick_roughness(f0: vec3<f32>, cos_theta: f32, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn d_ggx(roughness: f32, n_dot_h: f32) -> f32 {
    let alpha = roughness * roughness;
    let alpha2 = alpha * alpha;
    let d = (n_dot_h * alpha2 - n_dot_h) * n_dot_h + 1.0;
    return alpha2 / (PI * d * d);
}

// k for direct light: (roughness + 1)² / 8.
fn g_schlick(roughness: f32, n_dot_v: f32, n_dot_l: f32) -> f32 {
    let k = 0.125 * (roughness + 1.0) * (roughness + 1.0);
    let v = n_dot_v * (1.0 - k) + k;
    let l = n_dot_l * (1.0 - k) + k;
    return n_dot_v * n_dot_l / (v * l);
}

// A light's diffuse share (Lambert's, not yet times n·l) and its specular share times n·l: `l`
// towards the light, `v` towards the eye.
struct Shares {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
}

fn shares(l: vec3<f32>, albedo: vec3<f32>, v: vec3<f32>, n: vec3<f32>, metallic: f32, roughness: f32) -> Shares {
    let n_dot_l = max(0.001, dot(n, l));
    let n_dot_v = max(0.001, dot(n, v));
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let h = normalize(l + v);
    let n_dot_h = max(0.001, dot(n, h));
    let h_dot_v = max(0.001, dot(h, v));
    let fresnel = fresnel_schlick_roughness(f0, h_dot_v, roughness);
    let specular = fresnel * g_schlick(roughness, n_dot_v, n_dot_l) * d_ggx(roughness, n_dot_h) / (4.0 * n_dot_v * n_dot_l);
    let diffuse = (1.0 - fresnel) * mix(albedo, vec3<f32>(0.0), metallic) / PI;
    return Shares(diffuse, specular * n_dot_l);
}

// One edge's share of a polygon's vector form factor, its corners `a` and `b` (unit vectors from
// the point lit); nothing for an edge too short to have a direction.
fn edge(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let c = cross(a, b);
    let s = length(c);
    if s < 1e-6 {
        return vec3<f32>(0.0);
    }
    return c / s * acos(clamp(dot(a, b), -1.0, 1.0));
}

// Key light `k`: a one-sided rectangle facing the scene's centre. Diffuse from its exact
// projected solid angle (Lambert's polygon formula, the edges' sum), as a share of what a face at
// the scene's centre facing it takes; specular towards the point of the rectangle nearest the
// reflected ray (its hit on the rectangle's plane, kept inside the rectangle), its lobe widened
// by the rectangle's size and its energy kept. Nothing behind its plane.
fn key_light(k: u32, p: vec3<f32>, albedo: vec3<f32>, v: vec3<f32>, n: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let centre = frame.key_pos[k].xyz;
    let half_width = frame.key_width[k].xyz;
    let half_height = frame.key_height[k].xyz;
    let w = length(half_width);
    let h = length(half_height);
    let to_light = centre - p;
    let distance = length(to_light);
    // Towards the scene: the side it lights (turn_lights keeps the axes this way round).
    let facing = cross(half_height, half_width);
    if w < 1e-4 || h < 1e-4 || distance < 1e-3 || dot(-to_light, facing) <= 0.0 {
        return vec3<f32>(0.0);
    }
    let corner_0 = to_light - half_width - half_height;
    let corner_1 = to_light + half_width - half_height;
    let corner_2 = to_light + half_width + half_height;
    let corner_3 = to_light - half_width + half_height;
    if min(min(length(corner_0), length(corner_1)), min(length(corner_2), length(corner_3))) < 1e-3 {
        return vec3<f32>(0.0);
    }
    let l_0 = normalize(corner_0);
    let l_1 = normalize(corner_1);
    let l_2 = normalize(corner_2);
    let l_3 = normalize(corner_3);
    var form = edge(l_0, l_1) + edge(l_1, l_2) + edge(l_2, l_3) + edge(l_3, l_0);
    // Oriented towards the light, whichever way round the corners run.
    form *= sign(dot(form, to_light));
    let irradiance = max(0.0, 0.5 * dot(form, n)) / max(frame.key_pos[k].w, 1e-6);
    let l_centre = to_light / distance;
    let diffuse = shares(l_centre, albedo, v, n, metallic, roughness).diffuse * irradiance;

    let r = reflect(-v, n);
    let across = half_width / w;
    let upward = half_height / h;
    let normal = normalize(facing);
    let towards_plane = dot(r, normal);
    // Where the reflected ray meets the plane, else the point of the ray nearest the centre.
    var on_plane = p + r * max(dot(to_light, r), 0.0);
    if towards_plane < -1e-4 {
        on_plane = p + r * (dot(to_light, normal) / towards_plane);
    }
    let offset = on_plane - centre;
    let nearest = to_light + across * clamp(dot(offset, across), -w, w) + upward * clamp(dot(offset, upward), -h, h);
    let alpha = roughness * roughness;
    // The rectangle as a disc of its area.
    let size = sqrt(4.0 * w * h / PI);
    let widened = clamp(alpha + 0.5 * size / distance, 0.0, 1.0);
    let energy = (alpha / widened) * (alpha / widened);
    let specular = shares(normalize(nearest), albedo, v, n, metallic, roughness).specular * energy;
    return (diffuse + specular) * frame.key_light[k].rgb;
}

// The fill: a directional light, its specular scaled by `shading.x`.
fn fill_light(albedo: vec3<f32>, v: vec3<f32>, n: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let l = normalize(frame.fill_dir.xyz);
    let s = shares(l, albedo, v, n, metallic, roughness);
    return (s.diffuse * max(0.001, dot(n, l)) + s.specular * frame.shading.x) * frame.fill_colour.rgb;
}

// Khronos PBR Neutral (github.com/KhronosGroup/ToneMapping, Apache-2.0).
fn pbr_neutral(colour: vec3<f32>) -> vec3<f32> {
    let start = 0.8 - 0.04;
    let desaturation = 0.15;
    let x = min(colour.r, min(colour.g, colour.b));
    let offset = select(0.04, x - 6.25 * x * x, x < 0.08);
    var c = colour - offset;
    let peak = max(c.r, max(c.g, c.b));
    if peak < start {
        return c;
    }
    let d = 1.0 - start;
    let new_peak = 1.0 - d * d / (peak + d - start);
    c *= new_peak / peak;
    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(c, vec3<f32>(new_peak), g);
}
// What a surface facing `n` gets from the sky and the ground.
fn hemisphere(n: vec3<f32>) -> vec3<f32> {
    return mix(frame.ground.rgb, frame.sky.rgb, n.z * 0.5 + 0.5);
}

// How bright the surroundings are, seen along `r`, to a surface as rough as `roughness`: the
// ground, a bright band at the horizon, the sky; the rougher, the softer the change.
fn surroundings(r: vec3<f32>, roughness: f32) -> vec3<f32> {
    let soft = 0.08 + roughness * 0.9;
    let sky = smoothstep(-soft, soft, r.z);
    let horizon = exp(-pow(r.z / (0.12 + roughness * 0.5), 2.0)) * (1.0 - roughness * 0.7);
    return mix(frame.ground.rgb, frame.sky.rgb, sky) * ENVIRONMENT + frame.sky.rgb * horizon * HORIZON;
}

// How much brighter the reflected surroundings are than the light they give a matte face.
const ENVIRONMENT: f32 = 1.4;
const HORIZON: f32 = 0.8;

@fragment
fn fs(i: SolidOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var albedo = draw.albedo;
    if draw.params.w > 0.5 && i.colour.a > 0.5 {
        albedo = vec4<f32>(mix(i.colour.rgb, draw.tint.rgb, draw.tint.a), draw.albedo.a);
    }
    return shade(Out(i.pos, i.world, i.normal, i.clip), front, albedo, draw.params.x, draw.params.y, draw.coat.xy, draw.emission.rgb);
}

// A decal's picture (group 2), sRGB sampled into linear light, straight alpha.
@group(2) @binding(0) var decal_picture: texture_2d<f32>;
@group(2) @binding(1) var decal_sampler: sampler;

struct DecalIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}

struct DecalOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) clip: vec2<f32>,
    @location(3) uv: vec2<f32>,
}

@vertex
fn vs_decal(v: DecalIn) -> DecalOut {
    let world = draw.model * vec4<f32>(v.position, 1.0);
    let normal = normalize((draw.normal_matrix * vec4<f32>(v.normal, 0.0)).xyz);
    let clip = frame.view_proj * world;
    return DecalOut(clip, world.xyz, normal, clip.yw, v.uv);
}

// A printed picture: its colour, matte and not metal, as see-through as its pixel and its solid.
@fragment
fn fs_decal(i: DecalOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let picture = textureSample(decal_picture, decal_sampler, i.uv);
    // Its faces reach past the picture, which covers only 0…1.
    if any(i.uv < vec2<f32>(0.0)) || any(i.uv > vec2<f32>(1.0)) {
        discard;
    }
    let albedo = vec4<f32>(picture.rgb, picture.a * draw.albedo.a);
    return shade(Out(i.pos, i.world, i.normal, i.clip), front, albedo, 0.0, 0.6, vec2<f32>(0.0), vec3<f32>(0.0));
}

// A surface of `albedo` (linear, straight alpha), as metal and rough as said, under a clear layer
// as strong and rough as `coat` says, giving off `emission` (linear), lit and toned.
fn shade(i: Out, front: bool, surface: vec4<f32>, metal: f32, rough: f32, coat: vec2<f32>, emission: vec3<f32>) -> vec4<f32> {
    let n = normalize(select(-i.normal, i.normal, front));
    let v = towards_eye(i.world);
    let albedo = surface.rgb;
    let metallic = metal;
    let roughness = clamp(rough, 0.04, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let n_dot_v = max(0.001, dot(n, v));
    // The share the surroundings' reflection takes, the rest diffuse.
    let reflected = fresnel_schlick_roughness(f0, n_dot_v, roughness);
    let diffuse = albedo * (1.0 - metallic) * (1.0 - reflected);
    var colour = hemisphere(n) * diffuse;
    colour += surroundings(reflect(-v, n), roughness) * reflected * frame.shading.y;
    for (var k = 0u; k < 3u; k++) {
        if frame.key_light[k].w > 0.5 {
            colour += key_light(k, i.world, albedo, v, n, metallic, roughness);
        }
    }
    colour += fill_light(albedo, v, n, metallic, roughness);
    // The clear layer: a dielectric's reflection (F0 0.04: no albedo, not metal) at its own
    // roughness, taking its share of the light from what lies under it.
    if coat.x > 0.0 {
        let coat_roughness = clamp(coat.y, 0.04, 1.0);
        let coat_share = fresnel_schlick_roughness(vec3<f32>(0.04), n_dot_v, coat_roughness).x * coat.x;
        var layer = surroundings(reflect(-v, n), coat_roughness) * coat_share * frame.shading.y;
        for (var k = 0u; k < 3u; k++) {
            if frame.key_light[k].w > 0.5 {
                layer += key_light(k, i.world, vec3<f32>(0.0), v, n, 0.0, coat_roughness) * coat.x;
            }
        }
        layer += fill_light(vec3<f32>(0.0), v, n, 0.0, coat_roughness) * coat.x;
        colour = colour * (1.0 - coat_share) + layer;
    }
    colour += emission;
    colour *= frame.shading.z;
    if frame.shading.w > 0.5 {
        colour = pbr_neutral(colour);
    }
    colour = mix(colour, background_at(i.clip.x / i.clip.y), draw.params.z);
    return out_linear(vec4<f32>(colour, surface.a));
}
