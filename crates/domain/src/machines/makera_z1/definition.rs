//! The Makera Z1's machine definition: its machine, the models Makera makes for it, where a new stock goes on its
//! bed (centred in the work envelope); probing with the wired probe and the 3D probe, its
//! firmware, NC and anchors.

use std::sync::LazyLock;

use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::definition::{
    DefinitionJaw, DefinitionJog, DefinitionRules, DefinitionSimulator, MACHINE_USE, MachineCamera,
    MachineDefinition,
};
use crate::models::composition::{
    Constraint, Datum, Entity, GeometryRef, Model, NodeId, NodePath, OwnRef, Relation,
};
use crate::models::geometry::BoxFace;
use crate::operations::operation::ProbingTask;
use crate::probing::strategy::{MachineProbing, ProbingReaders, TaskMethod};
use crate::rules::stages::AnyRule;
use crate::tools::tool::{ProbeProfile, ProbeTouch};
use crate::tools::tool_numbers::{KeptNumber, ToolNumbers};
use openspindle_nc::numbers::format_millimetres;

use super::alarms::Z1_ALARMS;
use super::bed::{BED, TABLE_ORIGIN};
use super::diagnosis::z1_diagnosis_rules;
use super::firmware::z1_firmware;
use super::machine::{
    ANCHOR_1, ANCHOR_2, CAMERA, CAMERA_LENS, CAMERA_TARGET, MACHINE, SETTER_TOP_POINT, TABLE, TOOL_CHANGE,
    TOOL_SETTER, WORK_ENVELOPE, WORK_ENVELOPE_AT, WORK_ENVELOPE_SIZE, z1_machine,
};
use super::makera_cam::MAKERA_CAM;
use super::models::low_profile_vise::{SLIDING_JAW, Z1_LOW_PROFILE_VISE};
use super::models::z1_models;
use super::nc_codes::Z1_GLOSSARY;
use super::nc_grammar::{is_z1_park, read_z1_block, z1_vacuum_switch};
use super::probing_nc::{Z1_GENERIC_SPECS, Z1_PROBING_NC};
use super::program_rules::z1_rules;
use super::strategies::height_map::HEIGHT_MAP;
use super::strategies::routines::ROUTINES;
use super::wired_probe::blocks::Z1_PROBING_SECTIONS;
use super::wired_probe::grid::g32_grids;
use super::wired_probe::single_surface::touch_points;
use super::wired_probe::travel::CLEARANCE_Z;

/// The bed's top, facing up: what boards and fixtures rest on.
pub const BED_TOP: &str = "top-center";

/// The Makera Z1's machine definition id (`MachineDefinition::id`), as its rules name the machine they hold for: its
/// machine model's.
pub const MAKERA_Z1_ID: &str = MACHINE;

/// The firmware's probe slot: a Z touch probe, such as Makera's wired Probe 2.0.
pub const PROBE_TOOL: i64 = 0;
/// The firmware's 3D probe slot: the Z1 keeps its probe port on and its double tap off for it.
pub const PROBE_3D_TOOL: i64 = 9999;

/// The touch a task's probe needs on the Z1: the origin's and an inspection's touch X, Y and Z
/// with the 3D probe; a single surface's touch down along Z with either probe, the firmware
/// running its Z probe with T0 or T9999 active (ATCHandler, M495); every other only Z.
fn probes(task: ProbingTask, profile: &ProbeProfile) -> bool {
    match task {
        ProbingTask::Origin | ProbingTask::Inspection => profile.touch == ProbeTouch::Xyz,
        ProbingTask::SingleSurface => true,
        ProbingTask::Grid | ProbingTask::Outline => profile.touch == ProbeTouch::Z,
    }
}

/// The Z1's tool numbers (ATCHandler.cpp): its manual tool change asks for any number its NC
/// holds, from T1; the firmware keeps T0 for the probe, T9999 for the 3D probe and T8888 for the
/// laser module (M321 changes to it).
pub const Z1_TOOL_NUMBERS: ToolNumbers = ToolNumbers {
    tools: 1..=999_999,
    kept: &[
        KeptNumber { number: PROBE_TOOL, name: "probe", probe: true },
        KeptNumber { number: 8888, name: "laser module", probe: false },
        KeptNumber { number: PROBE_3D_TOOL, name: "3D probe", probe: true },
    ],
};

/// The firmware selects a Z touch probe as T0 and the 3D probe as T9999.
fn slot(profile: &ProbeProfile) -> Option<i64> {
    Some(if profile.touch == ProbeTouch::Z { PROBE_TOOL } else { PROBE_3D_TOOL })
}

/// The firmware selects a Z touch probe, such as Makera's wired Probe 2.0, as T0 and the 3D
/// probe as T9999, its own number for it. It finds origins with T9999 active (its 3D probing
/// routines, M480), touches a single surface with either active and probes everything else with
/// T0 active, the probe's laser (M494) too, as
/// its NC grammar reads them (`read_z1_block`). Its firmware's cycles perform the height map
/// (auto-leveling, G32) and the four origin strategies (the 3D probing routines, M480); the
/// generic touch-off and outline trace do the rest.
fn probing() -> MachineProbing {
    MachineProbing {
        probes,
        slot,
        nc: Z1_PROBING_NC,
        specs: Z1_GENERIC_SPECS.clone().into(),
        cycles: vec![TaskMethod::Grid(HEIGHT_MAP), TaskMethod::Origin(ROUTINES)],
        sections: Z1_PROBING_SECTIONS,
        readers: ProbingReaders { grids: g32_grids, touches: touch_points },
    }
}

/// The Z1's program rules, after every machine's.
fn program_rules(rules: &mut Vec<AnyRule<'_>>) {
    rules.extend(z1_rules().into_iter().map(AnyRule::Program));
}

/// The Z1's diagnosis rules: the homing failures its firmware alarms with.
fn diagnosis_rules(rules: &mut Vec<AnyRule<'_>>) {
    rules.extend(z1_diagnosis_rules().into_iter().map(AnyRule::Diagnosis));
}

/// A named point of a node of the machine's model, down `node` from its root.
fn machine_point(node: &[&str], id: &str) -> OwnRef {
    OwnRef::new(NodePath::of(node), Entity::point(id))
}

/// The Makera Z1's machine definition, read live: setups and the library refer to its models by id, and none is
/// copied.
pub static MAKERA_Z1: LazyLock<MachineDefinition> = LazyLock::new(makera_z1_definition);

/// A point of the machine's bed.
fn bed_point(id: &str) -> GeometryRef {
    GeometryRef {
        occurrence: NodeId::new(MACHINE_USE),
        node: NodePath::of(&[TABLE, BED]),
        entity: Entity::point(id),
    }
}

/// The Low Profile Vise's sliding jaw, its face (`SLIDING_JAW`) closing on the stock.
fn vise_jaw() -> DefinitionJaw {
    DefinitionJaw {
        model: Z1_LOW_PROFILE_VISE,
        face: OwnRef::new(NodePath::of(&[SLIDING_JAW]), Entity::point(SLIDING_JAW)),
    }
}

/// A stock's bottom face, which it rests by.
const BOTTOM: Entity = BoxFace::Bottom.entity();

/// How far the middle of the work envelope's top view is, along the table's axes, from the
/// point `point` of the node down `from` from the table: what a stock resting there is moved by
/// to centre it in the envelope.
fn to_envelope_middle(machine: &Model, from: &[&str], point: &str) -> Frame3 {
    let middle = [0, 1].map(|axis| WORK_ENVELOPE_AT[axis] + WORK_ENVELOPE_SIZE[axis] / 2.0);
    let mut node = machine.root.child(&NodeId::new(TABLE));
    let mut frame = Frame3::IDENTITY;
    for id in from {
        node = node.and_then(|node| node.child(&NodeId::new(id)));
        if let Some(node) = node {
            frame = frame.compose(&node.transform);
        }
    }
    let at = node.and_then(|node| node.point(point)).map_or([0.0; 3], |found| frame.apply(found.position));
    Frame3::at([round_nm(middle[0] - at[0]), round_nm(middle[1] - at[1]), 0.0])
}

/// A stock resting by its bottom on `other`, moved by `dof_offset` along it.
fn stock_on(other: GeometryRef, free: Frame3) -> Relation {
    let own = OwnRef::new(NodePath::root(), BOTTOM);
    Relation::Constrained {
        constraints: vec![Constraint::Coplanar { own, other, datum: Datum::Primary }],
        dof_offset: free,
    }
}

/// The Makera Z1 and Z1 Pro: the machine with its bed, setter and camera, Makera's fixtures for
/// it, a new stock centred in the work envelope on the bed; probing with the wired probe and the
/// 3D probe, and its anchors.
pub fn makera_z1_definition() -> MachineDefinition {
    let machine = z1_machine();
    let centred = to_envelope_middle(&machine, &[BED], BED_TOP);
    MachineDefinition {
        id: MAKERA_Z1_ID,
        name: "Makera Z1",
        device_models: &["Z1", "Z1 Pro"],
        image_url: "/images/makera_z1.png",
        machine,
        accessories: z1_models(),
        jaws: vec![vise_jaw()],
        stock_place: stock_on(bed_point(BED_TOP), centred),
        table: NodePath::of(&[TABLE]),
        bed: NodePath::of(&[TABLE, BED]),
        tool_setter: machine_point(&[TABLE, TOOL_SETTER], SETTER_TOP_POINT),
        tool_change: machine_point(&[TABLE], TOOL_CHANGE),
        table_origin: machine_point(&[TABLE, BED], TABLE_ORIGIN),
        work_envelope: NodePath::of(&[TABLE, WORK_ENVELOPE]),
        tool_numbers: Z1_TOOL_NUMBERS,
        probing: Some(probing()),
        firmware: Some(z1_firmware()),
        // Where the machine's model has it; its whole 4:3 picture, which its stream shows at
        // 640 × 480 unless the machine's configuration sets another size.
        camera: Some(MachineCamera {
            node: NodePath::of(&[TABLE, CAMERA]),
            lens: CAMERA_LENS,
            target: CAMERA_TARGET,
            fov: 45.0,
            aspect: 4.0 / 3.0,
            // From 640 × 480 up; 16:9 and 5:4 are the middle of its 4:3 picture.
            pictures: &[(640, 480), (800, 600), (1024, 768), (1280, 720), (1280, 1024), (1600, 1200)],
        }),
        // tools/z1-simulator, which plays a Z1 on the loopback address.
        simulator: Some(DefinitionSimulator { name: "Z1 Simulator", server: "tools/z1-simulator" }),
        // 1 mm at half its rate unless the user picks another.
        // As its SetWorkOffset is checked: to the micrometre.
        work_offset_tolerance: 0.001,
        jog: DefinitionJog {
            steps: &[0.01, 0.1, 1.0, 5.0, 10.0],
            step: 1.0,
            speeds: &[0.1, 0.25, 0.5, 1.0],
            speed: 0.5,
        },
        // Up to the clearance Makera configures (`coordinate.clearance_z`), which the firmware's
        // tool change and park rise to as well.
        clearance_retract: format!("G53 G0 Z{}", format_millimetres(CLEARANCE_Z)),
        // Makera CAM's toolpath and stock markers (`;@MKR|…`).
        cam_markers: Some(MAKERA_CAM),
        glossary: &Z1_GLOSSARY,
        alarms: &Z1_ALARMS,
        // Its park, the wired probe's routines, and the path control the firmware ignores.
        read_nc_block: read_z1_block,
        // G28 alone in its block, as Makera's CAM ends its programs.
        is_park: is_z1_park,
        // M851 and M852, the extend-out port the external extractor runs on.
        switches_vacuum: z1_vacuum_switch,
        anchors: &[ANCHOR_1, ANCHOR_2],
        rules: DefinitionRules { program: program_rules, diagnosis: diagnosis_rules },
        // It keeps Anchor 2 as an offset from Anchor 1, and places its tool setter and tool rack
        // from Anchor 1.
        anchors_follow_first: true,
    }
}
