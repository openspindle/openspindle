//! The Makera Z1 as a model (composition audit §3, §6 item 8): a model tagged Machine, which
//! Home lists and the Design page edits as any model, and which Fusion's machine is matched to by
//! name. Its root's frame is the machine's coordinates (MCS): the spindle's, X and Y as the
//! machine moves them, Z homing to 0 at the top of its travel.
//!
//! Below it the table, whose frame is at Anchor 1 on the aluminium bed's top (what the machine definition's
//! table coordinates were), carries the bed, the tool setter, the camera and the work envelope, and
//! has the anchors and the tool change position as points. As authored, the table is at Makera's
//! factory Anchor 1 with its top at machine Z 0; a machine occurrence puts it where its device has it
//! (its pose for `table`): at Anchor 1 as read, and its top as far below a tool's setter reading
//! as the setter's top is above it.

use crate::geometry::rotation::{Frame3, round_nm};
use crate::models::composition::{Category, JointMotion, Model, Node, Point};
use crate::primitives::Point3;

use super::bed::z1_bed;
use super::models::{aluminium, model_of};
use super::points::UP;

/// The machine model's id, as its machine definition's (`MachineDefinition::id`).
pub const MACHINE: &str = "makera-z1";

/// Its name, as Fusion's machine library names the Z1 without its 4th axis.
pub const MACHINE_NAME: &str = "Makera Z1 3 Axis";

/// The table's id among the machine's nodes.
pub const TABLE: &str = "table";

/// The tool setter's id among the table's nodes, and its top's among its points.
pub const TOOL_SETTER: &str = "tool-setter";
pub const SETTER_TOP_POINT: &str = "top";

/// The camera's id among the table's nodes, and its points'.
pub const CAMERA: &str = "camera";
pub const CAMERA_LENS: &str = "lens";
pub const CAMERA_TARGET: &str = "target";

/// The work envelope's id among the table's nodes, and its far corner's among its points.
pub const WORK_ENVELOPE: &str = "work-envelope";
pub const ENVELOPE_FAR: &str = "back-right-top";

/// The table's points: the anchors and where a manual tool change waits.
pub const ANCHOR_1: &str = "anchor-1";
pub const ANCHOR_2: &str = "anchor-2";
pub const TOOL_CHANGE: &str = "tool-change";

/// Makera's factory anchor positions, in machine X and Y. Anchor 1, the table's origin, is the
/// L-bracket's inner corner on the MDF bed: the bracket's outer corner is at X -15, Y -15.
pub const FACTORY_ANCHOR_1: [f64; 2] = [-192.4, -194.3];
pub const FACTORY_ANCHOR_2: [f64; 2] = [-103.9, -149.3];

/// The tool setter's top, from Anchor 1 on the aluminium bed's top: X and Y as the firmware has
/// it (`fill_cali_scripts` on the Z1 and Z1 Pro, ATCHandler.cpp:264–266); its height from no
/// Makera spec, 16.0 on the Z1 Pro, which a machine
/// use measures or confirms (its point `top` of `tool-setter`).
pub const SETTER_AT: [f64; 2] = [181.0, 181.0];
pub const SETTER_TOP: f64 = 16.0;

/// Where a manual tool change waits, from Anchor 1: `toolrack_offset_x` + 132 and `_y`.
pub const TOOL_CHANGE_AT: [f64; 2] = [48.78 + 132.0, 179.74];

/// The official three-axis work envelope, not the bed's size: how far the tool reaches in X, Y
/// and Z, from its front-left corner on the table, which is at `WORK_ENVELOPE_AT` from Anchor 1.
pub const WORK_ENVELOPE_SIZE: Point3 = [200.0, 200.0, 100.0];
pub const WORK_ENVELOPE_AT: [f64; 2] = [-12.0, -12.0];

/// The camera, on the frame left of the bed: its lens and the point on the bed's top it looks
/// at, from Anchor 1, with the spindle over Y 0. Measured from a picture of the L-bracket and the
/// bed's holes: its lens 96 mm above the aluminium bed, looking along X 41° down.
pub const CAMERA_LENS_AT: Point3 = [-64.0, 0.0, 96.0];
pub const CAMERA_TARGET_AT: Point3 = [46.0, 0.0, 0.0];

/// The tool setter: its top's centre, facing up, which a tool meets (`SETTER_TOP`).
fn tool_setter() -> Node {
    Node {
        transform: Frame3::at([SETTER_AT[0], SETTER_AT[1], 0.0]),
        points: vec![Point::new(SETTER_TOP_POINT, "Top", [0.0, 0.0, SETTER_TOP]).with_axis(UP)],
        ..Node::empty(TOOL_SETTER, "Tool Setter")
    }
}

/// The camera, fixed to the gantry: the bed moves along Y under it as under the spindle, so it
/// slides along the table's Y as far as the spindle is (its joint, through the work envelope).
fn camera() -> Node {
    let lens = CAMERA_LENS_AT;
    let target = [0, 1, 2].map(|axis| CAMERA_TARGET_AT[axis] - lens[axis]);
    let reach = WORK_ENVELOPE_AT[1];
    Node {
        transform: Frame3::at(lens),
        joint: JointMotion::Slider { axis: [0.0, 1.0, 0.0], min: reach, max: reach + WORK_ENVELOPE_SIZE[1] },
        points: vec![Point::new(CAMERA_LENS, "Lens", [0.0; 3]), Point::new(CAMERA_TARGET, "Target", target)],
        ..Node::empty(CAMERA, "Camera")
    }
}

/// The work envelope: its front-left corner on the table's top and its far corner.
fn work_envelope() -> Node {
    Node {
        transform: Frame3::at([WORK_ENVELOPE_AT[0], WORK_ENVELOPE_AT[1], 0.0]),
        points: vec![
            Point::new("front-left-bottom", "Front Left Bottom", [0.0; 3]),
            Point::new(ENVELOPE_FAR, "Back Right Top", WORK_ENVELOPE_SIZE),
        ],
        ..Node::empty(WORK_ENVELOPE, "Work Envelope")
    }
}

/// The table: its frame at Anchor 1 on the aluminium bed's top, at Makera's factory Anchor 1.
fn table() -> Node {
    let anchor_2 = [0, 1].map(|axis| round_nm(FACTORY_ANCHOR_2[axis] - FACTORY_ANCHOR_1[axis]));
    Node {
        transform: Frame3::at([FACTORY_ANCHOR_1[0], FACTORY_ANCHOR_1[1], 0.0]),
        points: vec![
            Point::new(ANCHOR_1, "Anchor 1", [0.0; 3]),
            Point::new(ANCHOR_2, "Anchor 2", [anchor_2[0], anchor_2[1], 0.0]),
            Point::new(TOOL_CHANGE, "Tool Change", [TOOL_CHANGE_AT[0], TOOL_CHANGE_AT[1], 0.0]),
        ],
        children: vec![z1_bed(), tool_setter(), camera(), work_envelope()],
        ..Node::empty(TABLE, "Table")
    }
}

/// The Makera Z1 and Z1 Pro, three-axis.
pub fn z1_machine() -> Model {
    let root = Node { children: vec![table()], ..Node::empty(MACHINE, MACHINE_NAME) };
    model_of(MACHINE, MACHINE_NAME, Category::Machine, root, aluminium())
}
