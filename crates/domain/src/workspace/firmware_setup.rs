//! Where a setup is on its machine, as its firmware's moves are placed (pure, so it lives in the domain).

use crate::firmware::firmware_model::{FirmwareSetup, MachineTable, StockBox};
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{NodeRef, Problem, Resolved};
use crate::setup::composition::work_origin;
use crate::setup::machine::setter_z;
use crate::setup::setup::Setup;
use crate::setup::solids::{boards_top, wall_solids};

/// Where the setup's machine has its table, its tool setter and where a tool change waits, from
/// the machine occurrence of the setup's assembly.
fn machine_table(
    kit: &MachineDefinition,
    resolved: &Resolved,
    table: &NodeRef,
) -> Result<MachineTable, Problem> {
    let origin = resolved.frame(table)?.origin;
    Ok(MachineTable {
        origin: [origin[0], origin[1]],
        setter: resolved.point_in(&kit.trigger(), table)?.position,
        tool_change: resolved.point_in(&kit.point(&kit.tool_change), table)?.position,
    })
}

/// Where the setup is on its machine, as its firmware's moves are placed, with its program
/// starting where the machine waits once homed (`FirmwareModel::home`); the problem that keeps
/// its composition from placing the machine, the stock or the work origin.
pub fn firmware_setup(plate: &Setup, kit: &MachineDefinition) -> Result<FirmwareSetup, Problem> {
    let setup = &plate.assembly;
    let (resolved, table) = (plate.resolved(), kit.table());
    let origin = work_origin(&resolved, &table)?;
    let stock = match plate.stock() {
        Some(_) => {
            let bounds = resolved.bounds_in(&resolved.stock()?, &table)?;
            Some(StockBox { min: bounds.min, max: bounds.max })
        }
        None => None,
    };
    let mut firmware_setup = FirmwareSetup {
        table: machine_table(kit, &resolved, &table)?,
        work_origin: origin,
        stock,
        support_z: boards_top(setup, &resolved, &table),
        solids: wall_solids(plate),
        start: None,
        tool: None,
        setter_z: setter_z(setup, &plate.source()),
    };
    if let Some(firmware) = &kit.firmware
        && let Some([x, y, z]) = firmware.table_position(&firmware_setup, firmware.home)
    {
        firmware_setup.start = Some([x - origin[0], y - origin[1], z - origin[2]]);
    }
    Ok(firmware_setup)
}

/// The same, for what reads only where the setup is: None, with the problem logged, where its
/// composition cannot place it.
pub fn placed_firmware_setup(plate: &Setup, kit: &MachineDefinition) -> Option<FirmwareSetup> {
    firmware_setup(plate, kit)
        .inspect_err(|problem| log::warn!("setup {}: its machine is not placed: {problem}", plate.id))
        .ok()
}
