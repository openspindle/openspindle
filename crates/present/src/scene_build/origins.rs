//! The Origin of the selected fixture, part or stock: a triad at its node's frame, as the setup's
//! composition places it. Added to the overlay layer, which comes back as it was while none of
//! them is selected or shown.

use std::sync::Arc;

use openspindle_ports::{Frame3, ItemRef, Outline};
use openspindle_scene::Segment;

use super::base::triad;
use super::nodes::{drawn, use_root};
use super::picks::ScenePick;
use super::solids::shown;
use super::{SceneSources, SetupLayout};

/// The last overlay layer with the triads, and what it was made from.
#[derive(Default)]
pub(super) struct OriginsMemo(Option<Held>);

/// The base layer (held, so its address identifies it), the frames and the layer with their
/// triads.
struct Held {
    overlays: Arc<Vec<Segment>>,
    frames: Vec<Frame3>,
    lines: Arc<Vec<Segment>>,
}

/// `overlays` with a triad at the Origin of each selected fixture, part and stock that shows,
/// memoised; the same `Arc` without one.
pub(super) fn layers(
    selection: &[ItemRef],
    outline: &Outline,
    layout: &[SetupLayout],
    sources: &dyn SceneSources,
    memo: &mut OriginsMemo,
    overlays: Arc<Vec<Segment>>,
) -> Arc<Vec<Segment>> {
    let frames: Vec<Frame3> = selection
        .iter()
        .filter_map(|item| {
            let ScenePick::Node { node, .. } = ScenePick::of_item(item)? else { return None };
            let index = outline.setups.iter().position(|plate| plate.id == *item.setup())?;
            let (plate, placed) = (outline.setups.get(index)?, layout.get(index)?);
            let drawing = drawn(plate)
                .iter()
                .any(|drawn| drawn.node.node.occurrence == node.occurrence && shown(plate, drawn, sources));
            let world = use_root(plate, &node.occurrence).filter(|_| drawing)?.world?;
            Some(world.moved(placed.root.origin))
        })
        .collect();
    if frames.is_empty() {
        memo.0 = None;
        return overlays;
    }
    if let Some(held) = &memo.0
        && Arc::ptr_eq(&held.overlays, &overlays)
        && held.frames == frames
    {
        return Arc::clone(&held.lines);
    }
    let mut lines = overlays.as_ref().clone();
    for frame in &frames {
        triad(frame, None, &mut lines);
    }
    let lines = Arc::new(lines);
    memo.0 = Some(Held { overlays, frames, lines: Arc::clone(&lines) });
    lines
}
