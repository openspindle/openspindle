//! The coordinates the tree's Coordinates shows, where each is on its setup's bed: a point mark,
//! white in a grey border, the selected ones' border in the selection's colour. No names: the
//! tree has them. Added to the mark layer, which comes back as it was while there are none.

use std::sync::Arc;

use openspindle_ports::{Outline, SetupId};
use openspindle_scene::{LineStyle, Mark, MarkShape, Shown};

use super::SetupLayout;

/// A point mark at `at`, its border the selection's colour when `selected`; a model's points are
/// marked alike (`model.rs`).
pub(super) fn point_mark(at: glam::Vec3, selected: bool) -> Mark {
    Mark {
        centre: at,
        shape: MarkShape::Point,
        style: if selected { LineStyle::Selection } else { LineStyle::PointBorder },
        opacity: 1.0,
        shown: Shown::Always,
    }
}

/// A coordinate on `setup`'s bed: `at` in table coordinates (a machine position where the setup's
/// table is on the machine, `machine_table`), and whether it is selected.
#[derive(Clone, Debug, PartialEq)]
pub struct CoordinateMark {
    pub setup: SetupId,
    pub at: [f64; 3],
    pub selected: bool,
}

/// What the layer with the marks was made from; the base layer is held, so its address
/// identifies it.
struct Key {
    marks: Arc<Vec<Mark>>,
    layout: u64,
    coordinates: Vec<CoordinateMark>,
}

/// The last mark layer with the coordinates, and what it was made from.
#[derive(Default)]
pub(super) struct CoordinateMemo(Option<(Key, Arc<Vec<Mark>>)>);

/// `marks` with a mark at each of `coordinates` whose setup is laid out, the selected ones last
/// (drawn over the rest), memoised; the same `Arc` without any.
pub(super) fn layers(
    coordinates: &[CoordinateMark],
    outline: &Outline,
    layout: (&[SetupLayout], u64),
    memo: &mut CoordinateMemo,
    marks: Arc<Vec<Mark>>,
) -> Arc<Vec<Mark>> {
    if coordinates.is_empty() {
        memo.0 = None;
        return marks;
    }
    if let Some((key, held)) = &memo.0
        && Arc::ptr_eq(&key.marks, &marks)
        && key.layout == layout.1
        && key.coordinates == coordinates
    {
        return Arc::clone(held);
    }
    let layout_of = |plate: &SetupId| {
        let index = outline.setups.iter().position(|item| item.id == *plate)?;
        layout.0.get(index)
    };
    let mut with_marks = marks.as_ref().clone();
    for selected in [false, true] {
        for mark in coordinates.iter().filter(|mark| mark.selected == selected) {
            let Some(layout) = layout_of(&mark.setup) else { continue };
            with_marks.push(point_mark(layout.table_point(mark.at), selected));
        }
    }
    let with_marks = Arc::new(with_marks);
    let key = Key { marks, layout: layout.1, coordinates: coordinates.to_vec() };
    memo.0 = Some((key, Arc::clone(&with_marks)));
    with_marks
}
