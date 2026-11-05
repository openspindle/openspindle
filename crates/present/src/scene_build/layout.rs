//! Where each setup is in the scene: the setups packed side by side, each with a layout root
//! frame its table coordinates go through, and its work coordinate system, read once, which its
//! toolpath and everything drawn in work coordinates go through.

use glam::{Mat4, Vec3};
use openspindle_mesh::Aabb;
use openspindle_ports::{BoundingBox, Frame3, Outline, SetupOutline, Visibility};
use openspindle_scene::{self as scene, Grid, Solid};

use super::convert::{aabb, frame_matrix, point};
use super::nodes::{Row, drawn, wcs};
use super::{PATH_DISPLAY_LIFT, SceneMemo, WORK_AXIS_LENGTH, visibility};

/// The gap between packed setups, millimetres.
pub const SETUP_GAP: f64 = 56.0;
/// The viewer draws this much around a bed.
pub(super) const BED_MARGIN: f64 = 7.0;
/// The reference grid lies this far below the bed.
const GRID_DROP: f64 = 0.8;

/// Where a setup is drawn once packed.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupLayout {
    /// The layout root frame: where the setup's table coordinates are in the scene, moved along X
    /// to pack the setups.
    pub root: Frame3,
    /// Its work coordinate system in table coordinates.
    pub wcs: Frame3,
    /// What the setup takes up, packed.
    pub envelope: BoundingBox,
    /// Its bed with the viewer's margin, packed; none without a bed.
    pub bed_area: Option<BoundingBox>,
}

impl SetupLayout {
    /// How far the setup is moved along X, millimetres.
    pub fn offset_x(&self) -> f64 {
        self.root.origin[0]
    }

    /// Table coordinates in the scene.
    pub fn table(&self) -> Mat4 {
        frame_matrix(&self.root)
    }

    /// A point in table coordinates in the scene.
    pub fn table_point(&self, at: [f64; 3]) -> Vec3 {
        self.table().transform_point3(point(at[0], at[1], at[2]))
    }

    /// The work coordinate system in the scene: the layout root only moves it.
    pub fn work_frame(&self) -> Frame3 {
        self.wcs.moved(self.root.origin)
    }

    /// Work coordinates in the scene.
    pub fn work(&self) -> Mat4 {
        self.table() * frame_matrix(&self.wcs)
    }

    /// Work coordinates in the scene, lifted as toolpaths are drawn, so that they show over the
    /// stock's top.
    pub fn lifted(&self) -> Mat4 {
        Mat4::from_translation(Vec3::Z * PATH_DISPLAY_LIFT as f32) * self.work()
    }
}

/// Packs the setups and bumps the layout's revision when where they go changed.
pub(super) fn refresh_layout(outline: &Outline, memo: &mut SceneMemo) {
    memo.layout_scratch.clear();
    let mut cursor: Option<f64> = None;
    for plate in &outline.setups {
        let path = memo.paths.get(&plate.id).and_then(|cache| cache.all);
        let bed_area = bed_of(plate).map(|bed| area_of(&bed));
        let frame = wcs(plate);
        let local = envelope(plate, &frame, bed_area.as_ref(), path.as_ref());
        let start = bed_area.as_ref().unwrap_or(&local).min[0];
        let offset_x = cursor.unwrap_or(start) - local.min[0];
        let shift = [offset_x, 0.0, 0.0];
        let envelope = local.translated(shift);
        cursor = Some(envelope.max[0] + SETUP_GAP);
        memo.layout_scratch.push(SetupLayout {
            root: Frame3::at(shift),
            wcs: frame,
            envelope,
            bed_area: bed_area.map(|area| area.translated(shift)),
        });
    }
    if memo.layout_scratch != memo.layout {
        std::mem::swap(&mut memo.layout, &mut memo.layout_scratch);
        memo.layout_revision += 1;
    }
}

/// The box the machine's nodes fill, in table coordinates; none where it draws none.
fn bed_of(plate: &SetupOutline) -> Option<BoundingBox> {
    drawn(plate)
        .iter()
        .filter(|drawn| drawn.row == Row::Bed)
        .map(|drawn| drawn.placed_bounds())
        .reduce(|a, b| a.union(&b))
}

/// What the viewer draws of a bed: the bed with a margin, down to its reference grid.
fn area_of(bed: &BoundingBox) -> BoundingBox {
    BoundingBox::new(
        [bed.min[0] - BED_MARGIN, bed.min[1] - BED_MARGIN, bed.min[2] - GRID_DROP],
        [bed.max[0] + BED_MARGIN, bed.max[1] + BED_MARGIN, bed.max[2]],
    )
}

/// The box that holds `points`.
fn holding(points: impl IntoIterator<Item = [f64; 3]>) -> Option<BoundingBox> {
    points.into_iter().map(|at| BoundingBox::new(at, at)).reduce(|a, b| a.union(&b))
}

/// What a setup takes up before packing: its bed area, everything else it draws (hidden or not,
/// so hiding moves nothing), its work origin's axes and its whole toolpath.
fn envelope(
    plate: &SetupOutline,
    frame: &Frame3,
    bed_area: Option<&BoundingBox>,
    path: Option<&BoundingBox>,
) -> BoundingBox {
    let length = WORK_AXIS_LENGTH;
    let tips = [[length, 0.0, 0.0], [0.0, length, 0.0], [0.0, 0.0, length]].map(|tip| frame.apply(tip));
    let axes = holding(std::iter::once(frame.origin).chain(tips))
        .unwrap_or(BoundingBox::new(frame.origin, frame.origin));
    let mut local = bed_area.map_or(axes, |area| area.union(&axes));
    for drawn in drawn(plate).iter().filter(|drawn| drawn.row != Row::Bed && drawn.row != Row::Part) {
        local = local.union(&drawn.placed_bounds());
    }
    if let Some(path) = path
        && let Some(mut placed) = holding(path.corners().map(|corner| frame.apply(corner)))
    {
        placed.max[2] += PATH_DISPLAY_LIFT;
        local = local.union(&placed);
    }
    local
}

/// The grid's lines are this far apart, and its area ends on them.
const GRID_STEP: f32 = 10.0;

/// The grid under `solids`, every model drawn (not toolpaths, tools or lights): their outer
/// bounds out to the next line past them (a bound on a line goes one line further), at their
/// floor, its lines and axes through `origin`. None without solids.
pub(super) fn grid_around(solids: &[Solid], origin: scene::Vec2, shown: Visibility) -> Option<Grid> {
    let bounds = solids.iter().map(Solid::bounds).reduce(Aabb::union)?;
    let below = |value: f32, from: f32| (((value - from) / GRID_STEP).ceil() - 1.0) * GRID_STEP + from;
    let above = |value: f32, from: f32| (((value - from) / GRID_STEP).floor() + 1.0) * GRID_STEP + from;
    let min = Vec3::new(below(bounds.min.x, origin.x), below(bounds.min.y, origin.y), bounds.min.z);
    let max = Vec3::new(above(bounds.max.x, origin.x), above(bounds.max.y, origin.y), bounds.max.z);
    Some(Grid {
        area: Aabb { min, max },
        origin,
        shown: shown != Visibility::Hide,
        opacity: visibility::strength(shown),
    })
}

/// Where the grid's axes cross: the work origin of the setup at `origin_setup` (the selected
/// one, else the first), so it follows the setup's origin as the setup's own axes do.
pub(super) fn grid_origin(layout: &[SetupLayout], origin_plate: Option<usize>) -> scene::Vec2 {
    let at = origin_plate.and_then(|i| layout.get(i)).or(layout.first());
    let origin = at.map_or(Vec3::ZERO, |plate| plate.work().transform_point3(Vec3::ZERO));
    scene::Vec2::new(origin.x, origin.y)
}

/// The reference grid of a scene without solids: under every packed bed (else every setup), its
/// lines and axes through `grid_origin`.
pub(super) fn grid_of(layout: &[SetupLayout], origin_plate: Option<usize>, shown: Visibility) -> Grid {
    let beds = layout.iter().filter_map(|plate| plate.bed_area).reduce(|a, b| a.union(&b));
    let area = beds.or_else(|| {
        layout
            .iter()
            .map(|plate| {
                let e = plate.envelope;
                BoundingBox::new(
                    [e.min[0] - BED_MARGIN, e.min[1] - BED_MARGIN, e.min[2] - GRID_DROP],
                    [e.max[0] + BED_MARGIN, e.max[1] + BED_MARGIN, e.min[2]],
                )
            })
            .reduce(|a, b| a.union(&b))
    });
    match area {
        Some(area) => Grid {
            area: aabb(&area),
            origin: grid_origin(layout, origin_plate),
            shown: shown != Visibility::Hide,
            opacity: visibility::strength(shown),
        },
        None => Grid::default(),
    }
}
