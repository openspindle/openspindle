//! A setup's assembly as the outline reads it: its tree of resolved nodes, its anchors, origin,
//! and assists.

use openspindle_domain::models::composition::OccurrenceSource;
use openspindle_domain::setup::machine::{
    anchors_from_device, is_added_anchor, setup_anchors, table_to_machine,
};
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::setup::solids::boards_top;
use openspindle_domain::workspace::machine_program::table_on_machine;
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_ports::{self as ports, AnchorOutline, AssemblyOutline};

fn assist_mode(mode: openspindle_machine_contract::assists::AssistMode) -> ports::AssistMode {
    use openspindle_machine_contract::assists::AssistMode as C;
    match mode {
        C::Device => ports::AssistMode::Device,
        C::On => ports::AssistMode::On,
        C::Off => ports::AssistMode::Off,
    }
}

/// The anchors the setup holds on the table, the first its origin; one of the machine definition's factory
/// positions named so ("Anchor 2 (default)"). None while it holds none of its own.
fn anchors(plate: &Setup) -> Vec<AnchorOutline> {
    let (setup, models) = (&plate.assembly, &plate.source());
    if !anchors_from_device(setup, models) {
        return Vec::new();
    }
    let (Some(to_machine), Ok(table)) = (table_to_machine(setup, models), plate.table()) else {
        return Vec::new();
    };
    // Marked on the boards over the table.
    let z = boards_top(setup, &plate.resolved(), &table);
    setup_anchors(setup, models)
        .into_iter()
        .map(|anchor| AnchorOutline {
            added: is_added_anchor(setup, &anchor.id, models),
            table_position: [anchor.position[0], anchor.position[1], z],
            machine_position: to_machine(anchor.position),
            id: anchor.id,
            name: anchor.name,
        })
        .collect()
}

/// Where `setup`'s work origin is in its machine's coordinates, as its machine definition's firmware places it;
/// None without the setup's reading of its device's tool setter, which places machine Z, or a machine definition.
fn firmware_origin(plate: &Setup) -> Option<[f64; 3]> {
    let kit = openspindle_domain::machines::catalog::definition_for_setup(plate)?;
    let firmware = kit.firmware.as_ref()?;
    let setup = openspindle_domain::workspace::firmware_setup::placed_firmware_setup(plate, kit)?;
    firmware.machine_position(&setup, setup.work_origin)
}

pub(crate) fn assembly_outline(plate: &Setup, state: &WorkspaceState) -> AssemblyOutline {
    let setup = &plate.assembly;
    let assists = &plate.assists;
    let origin = crate::origin::work_offset(plate);
    let _ = state;
    AssemblyOutline {
        origin_machine: origin.as_ref().map(|origin| origin.position),
        origin_factory: origin.is_some_and(|origin| origin.factory),
        firmware_origin: firmware_origin(plate),
        assists: ports::SetupAssists {
            vacuum: assist_mode(assists.vacuum),
            blow: assist_mode(assists.blow),
            bed_clean: assist_mode(assists.bed_clean),
            anti_static: assist_mode(assists.anti_static),
        },
        device_id: setup.device_id.clone(),
        machine_model: match &setup.machine.model {
            OccurrenceSource::Model { id } => Some(id.clone()),
            OccurrenceSource::FixedBox { .. }
            | OccurrenceSource::RelativeBox { .. }
            | OccurrenceSource::CoordinateSystem => None,
        },
        machine_table: table_on_machine(plate).ok(),
        anchors: anchors(plate),
        root: Some(crate::outline_nodes::tree(setup, &plate.source(), &plate.resolved())),
        wcs: setup.wcs.clone(),
        stock: setup.stock.clone(),
        part: setup.part.clone(),
    }
}
