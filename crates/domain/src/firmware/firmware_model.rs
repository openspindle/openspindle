//! How a kind of machine's firmware moves for the codes the preview leaves to it

use crate::motion::limits::MotionModel;
use crate::setup::solids::Solid;
use openspindle_nc::gcode::{GCodeFirmware, Point3};

/// The stock's box on the bed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockBox {
    pub min: Point3,
    pub max: Point3,
}

/// Where a setup's machine has its table and what a firmware moves to on it, as the machine occurrence
/// of the setup's assembly resolves them: the table's frame is the bed's coordinates, Anchor 1
/// on the aluminium bed's top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MachineTable {
    /// The table's origin in machine X and Y: Anchor 1 as the setup has it, else the machine's
    /// factory one.
    pub origin: [f64; 2],
    /// The tool setter's top, which a tool meets, in the table's coordinates.
    pub setter: Point3,
    /// Where a manual tool change waits, in the table's coordinates.
    pub tool_change: Point3,
}

/// Where a setup is on its machine, as its firmware's moves are placed in the setup's work
/// coordinates: machine X and Y through the table, and what probing touches.
#[derive(Debug, Clone)]
pub struct FirmwareSetup {
    /// Machine X and Y on the bed, and the machine's fixed points on it.
    pub table: MachineTable,
    /// The setup's work origin on the bed, where the preview's coordinates start.
    pub work_origin: Point3,
    /// The stock's box on the bed; None without stock.
    pub stock: Option<StockBox>,
    /// Bed Z of what carries the stock, the setup's bed or wasteboard: where probing off the
    /// stock touches.
    pub support_z: f64,
    /// Where the setup's enabled fixtures but its bed are solid on the bed (`fixture_solids`),
    /// which probing meets besides the stock and what carries it.
    pub solids: Vec<Solid>,
    /// Where the tool's tip is as the program starts, in the program's coordinates from the
    /// work origin: where the machine was at Run. None, the program starts at the work origin.
    pub start: Option<Point3>,
    /// The tool the machine holds as the program starts, which a tool change to changes
    /// nothing: one kept at Run. None, it holds none the program knows.
    pub tool: Option<i64>,
    /// The machine Z at which the tool in the spindle met the machine's tool setter, as the
    /// setup last read it from its device (`setup::machine::setter_z`): what places machine Z on
    /// the bed. None without a reading, which leaves machine Z unplaced.
    pub setter_z: Option<f64>,
}

/// How a kind of machine's firmware moves for the codes the preview leaves to it: machine
/// coordinates, probing routines and tool changes, from its source.
#[derive(Debug, Clone)]
pub struct FirmwareModel {
    /// The firmware as the preview follows it, for one parse of a setup set up on the machine.
    pub preview: fn(setup: &FirmwareSetup) -> Box<dyn GCodeFirmware>,
    /// Where the tip of the tool in the spindle is in the setup's table coordinates at a machine
    /// position, as the preview places the firmware's moves; None where the setup cannot place
    /// machine Z (no reading of the tool setter).
    pub table_position: fn(setup: &FirmwareSetup, machine: Point3) -> Option<Point3>,
    /// The machine position at which that tool's tip is at a point on the bed; None as for
    /// `table_position`.
    pub machine_position: fn(setup: &FirmwareSetup, bed: Point3) -> Option<Point3>,
    /// Where the machine waits once homed, in machine coordinates: where a setup's plan starts
    /// until a Run plans it from where the machine is.
    pub home: Point3,
    /// How fast it moves and where it stops between moves, as its planner has it. Its defaults'
    /// seek and feed rates are those its preview moves at where a program sets none
    /// (`GCodeFirmware::rates`), which a plan scales to the machine's own.
    pub motion: MotionModel,
}

impl FirmwareModel {
    /// See `FirmwareModel::preview`.
    pub fn preview(&self, setup: &FirmwareSetup) -> Box<dyn GCodeFirmware> {
        (self.preview)(setup)
    }

    /// See `FirmwareModel::table_position`.
    pub fn table_position(&self, setup: &FirmwareSetup, machine: Point3) -> Option<Point3> {
        (self.table_position)(setup, machine)
    }

    /// See `FirmwareModel::machine_position`.
    pub fn machine_position(&self, setup: &FirmwareSetup, bed: Point3) -> Option<Point3> {
        (self.machine_position)(setup, bed)
    }
}
