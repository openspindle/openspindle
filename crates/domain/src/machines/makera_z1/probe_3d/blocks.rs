//! The 3D probe's routines in the Z1's NC: their subcodes, and the routine a
//! line runs as the firmware reads it, which sections and the preview find in any NC file.
//! Combining operations checks them by number (`read_z1_block`), where M480.10 reads as M480.1.

use openspindle_nc::block::{NcWord, read_nc_block};

use crate::geometry::frame::Vec2;
use crate::probing::tasks::origin::params::{OriginStrategy, Probe3dCorner, corner_inward};

/// The firmware's 3D probing routines (ATCHandler's M480).
pub const ORIGIN_ROUTINE: f64 = 480.0;

/// The routine each subcode runs: 1 to 4 find an outside corner and 5 to 8 an inside one (back
/// left, back right, front right, front left), 9 a pocket's centre and 10 a boss's.
fn subcode_routine(subcode: u64) -> Option<(OriginStrategy, Option<Probe3dCorner>)> {
    use OriginStrategy::{BossCenter, InsideCorner, OutsideCorner, PocketCenter};
    use Probe3dCorner::{BackLeft, BackRight, FrontLeft, FrontRight};
    Some(match subcode {
        1 => (OutsideCorner, Some(BackLeft)),
        2 => (OutsideCorner, Some(BackRight)),
        3 => (OutsideCorner, Some(FrontRight)),
        4 => (OutsideCorner, Some(FrontLeft)),
        5 => (InsideCorner, Some(BackLeft)),
        6 => (InsideCorner, Some(BackRight)),
        7 => (InsideCorner, Some(FrontRight)),
        8 => (InsideCorner, Some(FrontLeft)),
        9 => (PocketCenter, None),
        10 => (BossCenter, None),
        _ => return None,
    })
}

/// The subcode that runs a routine.
pub fn routine_subcode(routine: OriginStrategy, corner: Probe3dCorner) -> u64 {
    let corner_code = match corner {
        Probe3dCorner::BackLeft => 1,
        Probe3dCorner::BackRight => 2,
        Probe3dCorner::FrontRight => 3,
        Probe3dCorner::FrontLeft => 4,
    };
    match routine {
        OriginStrategy::OutsideCorner => corner_code,
        OriginStrategy::InsideCorner => corner_code + 4,
        OriginStrategy::PocketCenter => 9,
        OriginStrategy::BossCenter => 10,
    }
}

/// The signs the firmware gives a routine's X and Y distances (ATCHandler's M480): a corner's X
/// towards its stock or pocket and its Y away from them, which sends the first corner's move out
/// towards −X and +Y; a centre's both plus.
pub fn distance_signs(corner: Option<Probe3dCorner>) -> Vec2 {
    let Some(corner) = corner else { return [1.0, 1.0] };
    let [in_x, in_y] = corner_inward(corner);
    [in_x, -in_y]
}

/// Whether a block runs one of the routines. As a number M480.10 is M480.1, so this cannot tell
/// which: `routine_of` reads the block as written.
pub fn runs_origin_routine(words: &[NcWord]) -> bool {
    words.iter().any(|word| {
        word.letter == 'M' && word.value.trunc() == ORIGIN_ROUTINE && word.value != ORIGIN_ROUTINE
    })
}

/// The routine a line runs, and its subcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRoutine {
    pub subcode: u64,
    pub routine: OriginStrategy,
    /// The corner a corner routine finds; None for a centre's.
    pub corner: Option<Probe3dCorner>,
}

/// The routine a line runs, and its subcode, from its M480 word as written: the firmware reads the
/// digits after the point as a whole number, so M480.10 is the boss's and M480.1 a corner's. None
/// for any other line or subcode.
pub fn routine_of(line: &str) -> Option<LineRoutine> {
    let block = read_nc_block(line);
    let word = block.words.iter().find(|word| word.letter == 'M' && word.value.trunc() == ORIGIN_ROUTINE)?;
    if block.problem.is_some() {
        return None;
    }
    // /\.(\d+)$/ on the word as written.
    let written = line.get(word.start..word.end)?;
    let (_, digits) = written.rsplit_once('.')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let subcode = digits.parse::<u64>().ok()?;
    let (routine, corner) = subcode_routine(subcode)?;
    Some(LineRoutine { subcode, routine, corner })
}
