//! What a kind of machine is and comes with (composition audit §3, §3b, §6): the machine itself,
//! a model tagged Machine whose frame is the machine's coordinates (MCS), with its bed, anchors,
//! tool setter, camera and work envelope as its nodes and points; the models made for it, read
//! live from the app and never copied; where a new setup's stock goes on its machine; and what its
//! machine decides, in plain functions: its NC, its firmware, its probing and its alarms. A copy of
//! its machine model in My Models (`Model::definition`), such as the one a device's anchor reads edit, is
//! a machine of the same machine definition.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use openspindle_nc::block::NcWord;
use serde::Serialize;

use crate::compile::nc_unit::{NcBlockEffect, NcGrammar, NcUnitState};
use crate::firmware::firmware_model::FirmwareModel;
use crate::geometry::rotation::Frame3;
use crate::models::composition::{
    Entity, GeometryRef, Model, ModelSource, Node, NodeId, NodePath, NodeRef, Occurrence, OccurrenceSource,
    OwnRef, Point, Relation,
};
use crate::models::model::{BoundingBox, points_bounds};
use crate::nc::cam_markers::CamMarkers;
use crate::primitives::Point3;
use crate::probing::strategy::MachineProbing;
use crate::rules::stages::AnyRule;
use crate::tools::tool_numbers::ToolNumbers;
use openspindle_nc::glossary::NcGlossaryEntry;

/// The id of a setup's occurrence of its machine, the root that relations to the machine name.
pub const MACHINE_USE: &str = "machine";

/// A camera fixed to the machine's frame: its node of the machine's model, whose points `lens`
/// and `target` are where its lens is and the point it looks at, its whole picture's vertical
/// field of view, degrees, and its width over its height, and the stream sizes it takes (width
/// and height, pixels), smallest first.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineCamera {
    pub node: NodePath,
    pub lens: &'static str,
    pub target: &'static str,
    pub fov: f64,
    pub aspect: f64,
    pub pictures: &'static [(u32, u32)],
}

/// What jogging its machine offers: the steps, mm, and the speeds, shares of the axes' maximum
/// rate, each with the one it starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefinitionJog {
    pub steps: &'static [f64],
    pub step: f64,
    pub speeds: &'static [f64],
    pub speed: f64,
}

/// The simulator of a machine definition's machine bundled with the app: its name, as the machine it plays
/// announces itself and Settings names it, and its server's folder beside the app's assets
/// (`tools/…`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefinitionSimulator {
    pub name: &'static str,
    pub server: &'static str,
}

/// The vertical field of view of a picture of `aspect` (width over height), taken from the middle
/// of the camera's whole picture as Espressif's camera driver crops its sensors': a wider one
/// loses the top and bottom, a narrower one the sides.
pub fn picture_fov(camera: &MachineCamera, aspect: f64) -> f64 {
    if aspect <= camera.aspect {
        return camera.fov;
    }
    let tall = ((camera.fov * PI) / 360.0).tan() * (camera.aspect / aspect);
    (tall.atan() * 360.0) / PI
}

/// What clears an alarm once its cause is fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AlarmClear {
    /// Unlocking.
    Unlock,
    /// A reset of the controller.
    Reset,
    /// Switching the machine off and on.
    Power,
}

/// An alarm the machine halts with: what it is, what it means, and what clears it once its cause
/// is fixed: unlocking, a reset of the controller, or switching the machine off and on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineAlarm {
    pub name: &'static str,
    pub meaning: &'static str,
    pub clear: AlarmClear,
}

/// The rules a machine definition's machine adds to every machine's, each to the list of all rules
/// (`rules::rules`): its program rules after every machine's, its diagnosis rules before the
/// generic alarm.
pub struct DefinitionRules {
    pub program: fn(&mut Vec<AnyRule<'_>>),
    pub diagnosis: fn(&mut Vec<AnyRule<'_>>),
}

/// A kind of machine: its machine as a model, the models made for it, and what its machine
/// decides.
pub struct MachineDefinition {
    /// Unique among machine definitions, and never changes.
    pub id: &'static str,
    pub name: &'static str,
    /// The device models it is for, as devices announce them.
    pub device_models: &'static [&'static str],
    /// A picture of the machine, bundled with the app.
    pub image_url: &'static str,
    /// The machine: a model tagged Machine, its root's frame the machine's coordinates.
    pub machine: Model,
    /// The models made for it, in the order the library lists them.
    pub accessories: Vec<Model>,
    /// The jaws of those that clamp, by their faces (`DefinitionJaw`).
    pub jaws: Vec<DefinitionJaw>,
    /// Where a new setup's stock goes on its machine: a relation to its machine's points.
    pub stock_place: Relation,
    /// The node of its machine whose frame is the table's coordinates, which setups read where
    /// things are in, and whose points are its anchors and its machine's own work offset.
    pub table: NodePath,
    /// The node of its machine that boards and fixtures rest on.
    pub bed: NodePath,
    /// Its tool setter's top, which a tool meets: the point a reading of the tool setter
    /// measures.
    pub tool_setter: OwnRef,
    /// Where a manual tool change waits.
    pub tool_change: OwnRef,
    /// The point Fusion's machine model calls its table point: where a part goes on a setup
    /// without stock.
    pub table_origin: OwnRef,
    /// The node of its machine whose box is how far the tool reaches, from its front-left corner.
    pub work_envelope: NodePath,
    /// The tool numbers its NC selects its tools by: those its cutting tools take, and those its
    /// firmware keeps, its probes'.
    pub tool_numbers: ToolNumbers,
    /// How it probes with the probes of the tool library; None for a machine that does not probe.
    pub probing: Option<MachineProbing>,
    /// How its firmware moves for what the preview leaves to it; None when the preview does not
    /// follow it.
    pub firmware: Option<FirmwareModel>,
    /// Its camera, where its machine has one; None when it has none.
    pub camera: Option<MachineCamera>,
    /// The simulator of its machine the app brings; None for none.
    pub simulator: Option<DefinitionSimulator>,
    pub jog: DefinitionJog,
    /// How far apart two work offsets may be and still be the same, mm, as its firmware compares
    /// the one it was told with the one it reports.
    pub work_offset_tolerance: f64,
    /// The NC block that retracts the tool to the machine's clearance height, moving only Z, in
    /// machine coordinates and millimetres. Compiling puts it at every operation boundary, before
    /// the spindle stops, so a tool left in the cut rises out of it turning and no later move
    /// drags it.
    pub clearance_retract: String,
    /// The markers the CAM made for the machine writes in its programs; None for none.
    pub cam_markers: Option<CamMarkers>,
    /// The codes of the machine's NC, as the G-code glossary lists them.
    pub glossary: &'static [NcGlossaryEntry],
    /// The alarms its firmware halts with, by the code its status reports.
    pub alarms: &'static BTreeMap<u32, MachineAlarm>,
    /// See `MachineDefinition::read_nc_block`.
    pub read_nc_block: NcGrammar,
    /// See `MachineDefinition::is_park`.
    pub is_park: fn(&[NcWord]) -> bool,
    /// See `MachineDefinition::switches_vacuum`.
    pub switches_vacuum: fn(&[NcWord]) -> Option<bool>,
    /// The ids of its machine's table's points that are its device's anchors, the table's origin
    /// first; their places in its machine's model are the factory's until a device's are read
    /// into a copy of it. The table's other points but its tool change are anchors its user added.
    pub anchors: &'static [&'static str],
    pub rules: DefinitionRules,
    /// Whether its firmware keeps its other anchors as offsets from the first, and places its
    /// tool setter and tool changer from it.
    pub anchors_follow_first: bool,
}

/// The jaw of one of a machine definition's accessories that clamps (a vise's sliding jaw): its face, a named point
/// of the model's jaw that closes on what it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct DefinitionJaw {
    pub model: &'static str,
    pub face: OwnRef,
}

impl std::fmt::Debug for MachineDefinition {
    /// Its id: a machine definition is known by it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("MachineDefinition").field(&self.id).finish()
    }
}

impl PartialEq for MachineDefinition {
    /// Machine definitions are the same when their ids are (`id` is unique among machine definitions).
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl MachineDefinition {
    /// The face of the jaw of its model `model` (`DefinitionJaw`); None for a model it names no jaw of.
    pub fn jaw(&self, model: &str) -> Option<&OwnRef> {
        self.jaws.iter().find(|jaw| jaw.model == model).map(|jaw| &jaw.face)
    }

    /// The anchor that has the table's origin's role, which a work origin is placed from where
    /// nothing else names one (`anchors`' first, by its role).
    pub fn origin_anchor(&self) -> Option<&'static str> {
        self.anchors.first().copied()
    }

    /// An occurrence of its machine, the root of a setup, as its machine definition has it: nothing read from a device.
    pub fn machine_use(&self) -> Occurrence {
        let model = OccurrenceSource::Model { id: self.machine.id.clone() };
        Occurrence::new(MACHINE_USE, &self.machine.name, model, None)
    }

    /// A node of its machine occurrence, down `path` in its machine's model.
    fn machine_node(&self, path: &NodePath) -> NodeRef {
        NodeRef::new(&NodeId::new(MACHINE_USE), path.clone())
    }

    /// The machine occurrence's table, whose frame is the table's coordinates.
    pub fn table(&self) -> NodeRef {
        self.machine_node(&self.table)
    }

    /// A point of the machine occurrence's table.
    pub fn table_point(&self, id: &str) -> GeometryRef {
        GeometryRef::new(&self.table(), Entity::point(id))
    }

    /// The machine occurrence's bed.
    pub fn bed(&self) -> NodeRef {
        self.machine_node(&self.bed)
    }

    /// A point of its machine, as the machine occurrence has it.
    pub fn point(&self, point: &OwnRef) -> GeometryRef {
        GeometryRef::new(&self.machine_node(&point.node), point.entity.clone())
    }

    /// The machine occurrence's tool setter's trigger: the point a tool meets it at.
    pub fn trigger(&self) -> GeometryRef {
        self.point(&self.tool_setter)
    }

    /// Its machine model's named point `point`, and where it is in the table's coordinates as
    /// the model has it; None for a point it has not, or not below its table.
    pub fn model_point(&self, point: &OwnRef) -> Option<(&Point, [f64; 3])> {
        let Entity::Point(id) = &point.entity else { return None };
        let (node, frame) = self.below_table(&point.node)?;
        let found = node.point(id)?;
        Some((found, frame.apply(found.position)))
    }

    /// How far its tool setter's trigger is above its table, mm, as its machine's model has it.
    pub fn trigger_height(&self) -> Option<f64> {
        self.model_point(&self.tool_setter).map(|(_, at)| at[2])
    }

    /// The node of its machine's model down `path`, which is below its table, and its frame in
    /// the table's coordinates.
    fn below_table(&self, path: &NodePath) -> Option<(&Node, Frame3)> {
        let below = path.ids().strip_prefix(self.table.ids())?;
        let mut node = self.machine.root.at(&self.table)?;
        let mut frame = Frame3::IDENTITY;
        for id in below {
            node = node.child(id)?;
            frame = frame.compose(&node.transform);
        }
        Some((node, frame))
    }

    /// The rules its machine adds to every machine's (`rules`).
    pub fn own_rules<'a>(&self) -> Vec<AnyRule<'a>> {
        let mut rules = Vec::new();
        (self.rules.program)(&mut rules);
        (self.rules.diagnosis)(&mut rules);
        rules
    }

    /// How far the tool reaches, in its machine's table's coordinates: the box of its work
    /// envelope's points there (the node `work_envelope`, below the table); None for a machine
    /// without one.
    pub fn work_area(&self) -> Option<BoundingBox> {
        let (node, frame) = self.below_table(&self.work_envelope)?;
        let corners: Vec<Point3> = node.points.iter().map(|point| frame.apply(point.position)).collect();
        (!corners.is_empty()).then(|| points_bounds(&corners))
    }

    /// A block of its own NC beyond plain three-axis machining, such as its probes' routines and
    /// its park, as combining operations reads it: what the block does, or why it is refused where
    /// it is. None for a block that is not one of its own, which combining reads as plain
    /// machining.
    pub fn read_nc_block(
        &self,
        words: &[NcWord],
        state: &NcUnitState,
    ) -> Option<Result<NcBlockEffect, String>> {
        (self.read_nc_block)(words, state)
    }

    /// Whether a block parks the machine, as the CAM made for it ends its programs. An operation
    /// may park only after its last move, and an NC file's Park after machining keeps or leaves
    /// out the parks its program closes with. False for every block of a machine without one.
    pub fn is_park(&self, words: &[NcWord]) -> bool {
        (self.is_park)(words)
    }

    /// Whether a block switches the machine's vacuum on (true) or off (false) itself, as the CAM
    /// made for it does around the spindle's start and stop; None for a block that does neither.
    pub fn switches_vacuum(&self, words: &[NcWord]) -> Option<bool> {
        (self.switches_vacuum)(words)
    }

    pub fn is_for(&self, device_model: &str) -> bool {
        self.device_models.contains(&device_model)
    }
}

impl ModelSource for MachineDefinition {
    /// Its machine, or one of the models made for it.
    fn model(&self, id: &str) -> Option<&Model> {
        std::iter::once(&self.machine).chain(&self.accessories).find(|model| model.id == id)
    }
}
