//! The one walk over a setup's resolved nodes (`SetupOutline::root`): which nodes draw, in what
//! row of the views' Visibility each shows, where they are in table coordinates, and the setup's
//! work coordinate system, read once.

use openspindle_ports::composition::{Frame3, MeshOutline, NodeId, NodeOutline};
use openspindle_ports::{BoundingBox, ItemRef, ModelRef, SetupOutline};

use super::SceneSources;
use super::convert::Normalised;

/// The row of the views' Visibility panel a node shows by, which its occurrence's role in its setup
/// names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Bed,
    Fixtures,
    Stock,
    Part,
}

impl Row {
    /// The machine's nodes the bed's, the stock's and the part's their own, the rest the
    /// fixtures'.
    pub(super) fn of(plate: &SetupOutline, node: &NodeOutline) -> Self {
        let id = &node.node.occurrence;
        match () {
            _ if plate.is_machine(id) => Self::Bed,
            _ if plate.is_stock(id) => Self::Stock,
            _ if plate.is_part(id) => Self::Part,
            _ => Self::Fixtures,
        }
    }
}

/// A node that draws: it has a mesh, its occurrence is on the machine and the setup places it.
pub(super) struct Drawn<'a> {
    pub(super) node: &'a NodeOutline,
    pub(super) mesh: &'a MeshOutline,
    /// The node's frame, in table coordinates.
    pub(super) world: Frame3,
    pub(super) row: Row,
}

impl Drawn<'_> {
    /// Where the node's mesh is, in table coordinates.
    pub(super) fn mesh_frame(&self) -> Frame3 {
        self.world.compose(&self.mesh.frame)
    }

    /// The box its mesh fills, along the bed's axes.
    pub(super) fn placed_bounds(&self) -> BoundingBox {
        let frame = self.mesh_frame();
        let corners = self.mesh.bounding_box.normalised().corners().map(|corner| frame.apply(corner));
        let first = BoundingBox::new(corners[0], corners[0]);
        corners.iter().fold(first, |bounds, &corner| bounds.union(&BoundingBox::new(corner, corner)))
    }

    /// Whether its occurrence is hidden by its own eye.
    pub(super) fn hidden(&self, plate: &SetupOutline, sources: &dyn SceneSources) -> bool {
        !sources.hides_nothing() && sources.hidden(&ItemRef::of_use(&plate.id, &self.node.node.occurrence))
    }
}

/// Every node of the setup that draws, parents before their children.
pub(super) fn drawn(plate: &SetupOutline) -> Vec<Drawn<'_>> {
    fn walk<'a>(plate: &SetupOutline, node: &'a NodeOutline, out: &mut Vec<Drawn<'a>>) {
        if let (true, Some(mesh), Some(world)) = (!node.suppressed, &node.mesh, node.world) {
            out.push(Drawn { node, mesh, world, row: Row::of(plate, node) });
        }
        for child in &node.children {
            walk(plate, child, out);
        }
    }
    let mut out = Vec::new();
    if let Some(root) = &plate.assembly.root {
        walk(plate, root, &mut out);
    }
    out
}

/// The root node of the occurrence `occurrence`, which has the occurrence's frame.
pub(crate) fn use_root<'a>(plate: &'a SetupOutline, use_id: &NodeId) -> Option<&'a NodeOutline> {
    fn find<'a>(node: &'a NodeOutline, use_id: &NodeId) -> Option<&'a NodeOutline> {
        match node.node.occurrence == *use_id && node.node.node.is_root() {
            true => Some(node),
            false => node.children.iter().find_map(|child| find(child, use_id)),
        }
    }
    find(plate.assembly.root.as_ref()?, use_id)
}

/// The box that holds what the occurrence `occurrence` draws, in table coordinates; None where it draws
/// nothing.
pub(crate) fn use_bounds(plate: &SetupOutline, use_id: &str) -> Option<BoundingBox> {
    drawn(plate)
        .iter()
        .filter(|drawn| drawn.node.node.occurrence.as_str() == use_id)
        .map(Drawn::placed_bounds)
        .reduce(|a, b| a.union(&b))
}

/// The model of the first node of the occurrence `id` that draws one.
pub(super) fn model_of<'a>(plate: &'a SetupOutline, id: &NodeId) -> Option<&'a ModelRef> {
    drawn(plate).into_iter().find(|drawn| drawn.node.node.occurrence == *id).map(|drawn| &drawn.mesh.source)
}

/// The setup's work coordinate system in table coordinates, where the composition places it: the
/// bed's own where it cannot (its problem says why; no program compiles without it). Everything
/// drawn in work coordinates goes by this.
pub(crate) fn wcs(plate: &SetupOutline) -> Frame3 {
    plate.wcs.unwrap_or_default()
}
