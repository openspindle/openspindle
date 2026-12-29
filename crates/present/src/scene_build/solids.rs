//! The solids layer: one walk over each setup's resolved nodes (`nodes::drawn`), each node's mesh
//! at its frame, as the views' Visibility shows its row (`Row`). The stock is drawn as CAM
//! programs draw it: two see-through slabs without edges, its body and its top as its occurrence's
//! material and colour make them.

use glam::Mat4;
use openspindle_mesh::Rgba;
use openspindle_ports::{BoundingBox, Finish, ModelRef, Outline, Rgb, SetupOutline, Visibility};
use openspindle_scene::{self as scene, Solid};

use super::convert::{Normalised, aabb, frame_matrix};
use super::nodes::{Drawn, Row, drawn};
use super::picks::{ScenePick, ScenePicks};
use super::visibility::{stock_opacity, strength};
use super::{SceneSources, SetupLayout};

/// The gap between the stock's body and its top slab, far below a pixel.
const STOCK_SLAB_GAP: f64 = 0.01;

/// How a node is drawn where its model has no colour.
const NEUTRAL: Finish = Finish::matte(Rgb::hex(0x9a9a9a), 0.95);

/// Whether `drawn` shows: its row is not Hide, and its occurrence is not hidden by its own eye.
pub(super) fn shown(plate: &SetupOutline, drawn: &Drawn<'_>, sources: &dyn SceneSources) -> bool {
    sources.visibility().row(drawn.row) != Visibility::Hide && !drawn.hidden(plate, sources)
}

pub(super) fn build_solids(
    outline: &Outline,
    layout: &[SetupLayout],
    sources: &dyn SceneSources,
    picks: &ScenePicks,
) -> Vec<Solid> {
    let mut solids = Vec::new();
    let visibility = sources.visibility();
    for (plate, placed) in outline.setups.iter().zip(layout) {
        let nodes = drawn(plate);
        let part_shown = nodes.iter().any(|node| node.row == Row::Part && shown(plate, node, sources));
        for node in nodes.iter().filter(|node| shown(plate, node, sources)) {
            let pick = picks.id(&ScenePick::of_use(&plate.id, node.node.node.occurrence.as_str()));
            let strength = strength(visibility.row(node.row));
            match node.row {
                Row::Stock => {
                    let opacity = stock_opacity(visibility.stock, part_shown);
                    slabs(node, placed, opacity, pick, &mut solids);
                }
                Row::Bed | Row::Fixtures | Row::Part => {
                    let finish = drawn_finish(node, sources);
                    solids.push(Solid {
                        fallback: aabb(&node.mesh.bounding_box.normalised()),
                        // A box has no mesh: none is ever fetched for it.
                        mesh: sources.mesh(&node.mesh.source).cloned(),
                        placement: placed.table() * frame_matrix(&node.mesh_frame()),
                        finish: scene_finish(finish.as_ref().unwrap_or(&NEUTRAL), strength),
                        edges: true,
                        // A node of no material is drawn in its mesh's own colours.
                        own_colours: finish.is_none() && own_colours(&node.mesh.source),
                        pick,
                        // The part shows through the stock around it, and is picked there.
                        pick_through: node.row == Row::Part,
                    })
                }
            }
        }
    }
    solids
}

/// The stock's body and its thin top slab, see-through faces only, in the node's frame: the body
/// in the node's finish, the top in its top's (a PCB blank's copper).
fn slabs(
    node: &Drawn<'_>,
    placed: &SetupLayout,
    opacity: f32,
    pick: Option<scene::PickId>,
    out: &mut Vec<Solid>,
) {
    let bounds = node.mesh.bounding_box.normalised();
    let top = bounds.max[2];
    let height = top - bounds.min[2];
    let thickness = (0.05 * height).clamp(0.02, 0.2);
    let top_min = (top - thickness).max(bounds.min[2]);
    let body_max = top_min - STOCK_SLAB_GAP;
    let placement: Mat4 = placed.table() * frame_matrix(&node.mesh_frame());
    let body = node.node.finish.unwrap_or(NEUTRAL);
    let top_finish = node.node.top.unwrap_or(body);
    let mut slab = |min_z: f64, max_z: f64, finish: &Finish| {
        out.push(Solid {
            fallback: aabb(&BoundingBox::new(
                [bounds.min[0], bounds.min[1], min_z],
                [bounds.max[0], bounds.max[1], max_z],
            )),
            mesh: None,
            placement,
            finish: scene_finish(finish, opacity),
            edges: false,
            own_colours: false,
            pick,
            pick_through: false,
        });
    };
    if body_max > bounds.min[2] {
        slab(bounds.min[2], body_max, &body);
    }
    slab(top_min, top, &top_finish);
}

/// How a node is drawn: its finish, else the library material it is drawn in (`sources`); None
/// for no material, or a library material no longer there.
pub(crate) fn drawn_finish(node: &Drawn<'_>, sources: &dyn SceneSources) -> Option<Finish> {
    node.node.finish.or_else(|| {
        let library = sources.materials()?;
        node.node.appearance.as_deref().and_then(|id| library.material(id)).map(Finish::material)
    })
}

/// Whether a model is drawn in its own colours: one of the Models library (a Fusion fixture's
/// parts among them) or of the project, not a bundled one or a box, drawn in its fixture's colour.
pub(crate) fn own_colours(model: &ModelRef) -> bool {
    matches!(model, ModelRef::Library { .. } | ModelRef::Project { .. })
}

pub(super) fn scene_finish(finish: &Finish, opacity: f32) -> scene::Finish {
    let [r, g, b] = finish.color.0;
    let [er, eg, eb] = finish.emission.0;
    scene::Finish {
        colour: Rgba::opaque(r, g, b),
        metallic: finish.metalness,
        roughness: finish.roughness,
        opacity: (finish.opacity * opacity).clamp(0.0, 1.0),
        clearcoat: finish.clearcoat,
        clearcoat_roughness: finish.clearcoat_roughness,
        emission: Rgba::opaque(er, eg, eb),
    }
}
