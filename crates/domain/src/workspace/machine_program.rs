//! Positions between a setup and its machine (pure, so it lives in the domain): where its table is
//! on the machine (`table_on_machine`), read from the setup's assembly, which places a point
//! of the table in machine coordinates and back, and what the setup puts on the simulator's bed.

use openspindle_machine_contract::simulator::{SimulatedBed, SimulatedStock};

use crate::geometry::rotation::{Frame3, round_nm};
use crate::machines::catalog::definition_for_setup;
use crate::models::composition::Problem;
use crate::setup::machine::{anchors_from_device, setter_read_at, setter_z};
use crate::setup::setup::Setup;
use openspindle_nc::gcode::Point3;

use super::firmware_setup::placed_firmware_setup;

/// Why a setup's position cannot be told in machine coordinates.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Unplaced {
    /// Its anchors are its machine model's factory places, not read from its machine: they
    /// would put X and Y where the machine's own anchors are not.
    #[error("Read the machine's anchors first.")]
    AnchorsNotRead,
    /// Its composition does not place its table or its work origin.
    #[error("{0}")]
    Unresolved(Problem),
}

impl From<Problem> for Unplaced {
    fn from(problem: Problem) -> Self {
        Self::Unresolved(problem)
    }
}

/// Where a setup's machine has its table, in machine coordinates, as far as its composition knows
/// it: X and Y once its anchors are read from its machine, Z once its tool setter is, for the tool
/// the setter measured (`setter_read_at`, when that reading was read).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableOnMachine {
    pub frame: Frame3,
    /// When the tool setter reading that places Z was read (ms since the epoch, by the
    /// controller's clock); None while Z is not known. Z is the tool's that met the setter then.
    pub setter_read_at: Option<f64>,
}

impl TableOnMachine {
    /// Whether Z is known: a tool setter reading placed it.
    pub fn z_known(&self) -> bool {
        self.setter_read_at.is_some()
    }

    /// A point of the table in machine coordinates, for the tool the setter measured, to the
    /// nanometre; None while Z is not known.
    pub fn to_machine(&self, point: Point3) -> Option<Point3> {
        self.z_known().then(|| self.frame.apply(point).map(round_nm))
    }

    /// A machine position, for the tool the setter measured, on the table, to the nanometre;
    /// None while Z is not known.
    pub fn from_machine(&self, machine: Point3) -> Option<Point3> {
        self.z_known().then(|| self.frame.local(machine).map(round_nm))
    }
}

/// The setup's table on its machine (`TableOnMachine`); refused until its anchors are read.
pub fn table_on_machine(plate: &Setup) -> Result<TableOnMachine, Unplaced> {
    if !anchors_from_device(&plate.assembly, &plate.source()) {
        return Err(Unplaced::AnchorsNotRead);
    }
    let frame = plate.resolved().frame(&plate.table()?)?;
    let (assembly, models) = (&plate.assembly, plate.source());
    let setter_read_at = setter_z(assembly, &models).and_then(|_| setter_read_at(assembly, &models));
    Ok(TableOnMachine { frame, setter_read_at })
}

/// What the setup positions on its machine's bed, in machine coordinates as the preview places
/// them: its stock's box and what carries it. The simulator probes against it. None without the
/// setup's reading of its device's tool setter, which places machine Z, and on a machine no machine definition
/// has.
pub fn simulated_bed_of(plate: &Setup) -> Option<SimulatedBed> {
    let kit = definition_for_setup(plate)?;
    let firmware = kit.firmware.as_ref()?;
    let setup = placed_firmware_setup(plate, kit)?;
    let on = |point: Point3| firmware.machine_position(&setup, point);
    let support = on([0.0, 0.0, setup.support_z])?[2];
    let Some(stock) = &setup.stock else { return Some(SimulatedBed { stock: None, support }) };
    let [min_x, min_y, _] = on(stock.min)?;
    let [max_x, max_y, top] = on(stock.max)?;
    Some(SimulatedBed {
        stock: Some(SimulatedStock { min: [min_x, min_y], max: [max_x, max_y], top }),
        support,
    })
}
