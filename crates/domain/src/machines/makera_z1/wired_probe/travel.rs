//! Where the Z1's probing moves in machine Z, and its travel to an anchored start.

use crate::probing::placement::AnchorStart;
use openspindle_machine_contract::commands::TRAVEL_MARGIN;
use openspindle_nc::numbers::format_millimetres;

/// A range of machine Z, mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MachineZRange {
    pub min: f64,
    pub max: f64,
}

/// Machine Z the Z1 moves in (G53): the firmware stops a move above Z -1, its soft limit, and
/// below `soft_endstop.z_min`, -102 in Makera's Z1 and Z1 Pro configurations.
pub const MACHINE_Z: MachineZRange = MachineZRange { min: -102.0, max: -1.0 };

/// The longest search down the Z1 admits (`TRAVEL_MARGIN` inside both soft limits): a touch ends
/// in machine Z no lower than `MACHINE_Z.min` plus the margin, and begins no higher than
/// `MACHINE_Z.max` minus it.
pub const PROBE_TRAVEL_LIMIT: f64 = MACHINE_Z.max - MACHINE_Z.min - 2.0 * TRAVEL_MARGIN;

/// Where probing rises to before it moves in X and Y, as Makera Studio's probing does: the
/// clearance Makera configures (`coordinate.clearance_z`), 2 mm under the soft limit so height
/// compensation cannot lift a G53 move past it.
pub const CLEARANCE_Z: f64 = -3.0;

/// Where an anchored start's coordinates come from, as its program's comment says: the machine
/// model's factory places, or those read from the machine's configuration.
pub(crate) fn provenance(factory: bool) -> &'static str {
    match factory {
        true => "FACTORY DEFAULT coordinates - verify against the machine before Run",
        false => "firmware configuration snapshot",
    }
}

/// An anchor id as `JSON.stringify` writes it.
pub(crate) fn quoted(id: &str) -> String {
    serde_json::Value::from(id).to_string()
}

/// Ordinary queued moves to an anchored start, a touch point's or a 3D probing routine's: up to
/// the clearance, then over it.
pub fn anchor_travel(start: &AnchorStart) -> Vec<String> {
    vec![
        format!(
            "; Probe placement: stored anchor {}; {}.",
            quoted(&start.anchor.id),
            provenance(start.factory)
        ),
        "; Rises to the machine's clearance before moving in X and Y; verify homing.".to_owned(),
        format!("G53 G0 Z{}", format_millimetres(CLEARANCE_Z)),
        format!("G53 G0 X{} Y{}", format_millimetres(start.machine[0]), format_millimetres(start.machine[1])),
    ]
}
