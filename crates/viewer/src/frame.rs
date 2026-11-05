//! The view's frame uniform and what identifies a frame.

use std::sync::Arc;

use openspindle_scene::{OrbitCamera, Vec2};

use crate::ids::IdKey;
use crate::lights::{kelvin, light, turn_lights};
use crate::record::mat;
use crate::uniforms::FrameUniform;
use crate::{EDGE_LIFT, EDGE_WIDTH, FILL, GL_TO_WGPU, GROUND, RenderInput, SKY, lines};

/// What a view's id image would show for `input`.
pub(crate) fn id_key(input: &RenderInput<'_>, frame: &FrameUniform) -> IdKey {
    IdKey {
        view_proj: frame.view_proj,
        viewport: input.target.viewport_px.map(|v| v.max(1)),
        toolpaths: Arc::as_ptr(&input.scene.toolpaths) as usize,
        show_rapids: input.look.show_rapids,
    }
}

/// The view's frame uniform: camera, viewport, palette, lights, hover.
pub(crate) fn frame_uniform(input: &RenderInput<'_>) -> FrameUniform {
    let (camera, look, live, target) = (input.camera, input.look, input.live, input.target);
    let rig = &look.rig;
    let ppp = target.pixels_per_point.max(0.25);
    let [w, h] = target.viewport_px.map(|v| v.max(1) as f32);
    let size_points = Vec2::new(w, h) / ppp;
    let view_proj = GL_TO_WGPU * camera.view_projection(size_points);
    let mm_per_point = camera.world_per_point(size_points.y);
    let edge = (EDGE_WIDTH.0 / mm_per_point.max(1e-6)).clamp(EDGE_WIDTH.1, EDGE_WIDTH.2);
    let words = |pick| {
        let [lo, hi, has] = lines::pick_words(pick);
        [lo, hi, has, 0]
    };
    let (right, up) = camera.axes();
    let back = camera.back();
    // Orthographic: the same way back to the eye from everywhere; in perspective, from the eye.
    let orthographic = if camera.perspective() { 0.0 } else { 1.0 };
    let mut frame = FrameUniform {
        view_proj: mat(view_proj),
        eye: camera.eye().extend(1.0).to_array(),
        back: back.extend(orthographic).to_array(),
        viewport: [w, h],
        ppp,
        edge_bias: edge_bias(camera),
        background: look.palette.background.to_srgb_f32(),
        background_top: look.palette.background_top.to_srgb_f32(),
        hover: words(live.hover),
        highlight: words(live.highlight),
        sky: light(SKY, rig.sky),
        ground: light(GROUND, rig.ground),
        key_dir: [0.0; 4],
        key_colour: kelvin(rig.keys[0].temperature, rig.keys[0].intensity),
        fill_dir: [0.0; 4],
        fill_colour: light(FILL.1, rig.fill_intensity),
        style_colour: lines::style_colours(&look.palette),
        style_width: lines::style_widths(edge),
        key_pos: [[0.0; 4]; 3],
        key_width: [[0.0; 4]; 3],
        key_height: [[0.0; 4]; 3],
        key_light: [[0.0; 4]; 3],
        shading: [
            rig.fill_specular.clamp(0.0, 1.0),
            rig.environment.max(0.0),
            rig.exposure.max(0.0),
            if rig.tone_mapping { 1.0 } else { 0.0 },
        ],
    };
    turn_lights(&mut frame, input, right, up, back);
    frame
}

/// `EDGE_LIFT` in depth units (clip z over w): in perspective, as it is at the target's depth.
pub(crate) fn edge_bias(camera: &OrbitCamera) -> f32 {
    let (near, far) = camera.near_far();
    let range = (far - near).max(1e-3);
    if !camera.perspective() {
        return EDGE_LIFT / range.max(1.0);
    }
    let depth = camera.depth(camera.target).max(near);
    EDGE_LIFT * far * near / (range * depth * depth)
}
