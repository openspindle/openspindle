//! The blocks of the wired probe's NC on the Z1, read the same way
//! wherever they are read: combining operations checks them (`read_z1_block`), sections and
//! previews find them in any NC file.

use std::collections::HashMap;

use openspindle_nc::block::{NcBlock, NcWord};

use crate::machines::makera_z1::definition::PROBE_3D_TOOL;
use crate::machines::makera_z1::nc_grammar::is_z1_wait;
use crate::machines::makera_z1::probe_3d::blocks::runs_origin_routine;
use crate::probing::probe::ProbingSections;

/// The firmware's own routines (ATCHandler's M495): its Z probe, and its auto-leveling grid.
pub const FIRMWARE_ROUTINE: f64 = 495.0;
/// The rectangular grid the firmware probes and compensates with (CartGridStrategy's G32).
pub const GRID: f64 = 32.0;
/// Straight probing moves that stop at a touch.
pub const TOUCH_CODES: [f64; 4] = [38.2, 38.3, 38.4, 38.5];
/// M370 clears height compensation; M494, M494.1 and M494.2 switch the probe's indicator.
pub const PROBE_SETUP_CODES: [f64; 4] = [370.0, 494.0, 494.1, 494.2];

fn has_code(words: &[NcWord], letter: char, code: f64) -> bool {
    words.iter().any(|word| word.letter == letter && word.value == code)
}

fn has_letter(words: &[NcWord], letter: char) -> bool {
    words.iter().any(|word| word.letter == letter)
}

/// A probing block's words by letter, when every one is `allowed` and none repeats but G (the
/// last G kept); None otherwise. Probing blocks carry every value they need explicitly.
pub fn probe_fields(words: &[NcWord], allowed: &[char]) -> Option<HashMap<char, f64>> {
    let mut values = HashMap::new();
    for word in words {
        if !allowed.contains(&word.letter) || (word.letter != 'G' && values.contains_key(&word.letter)) {
            return None;
        }
        values.insert(word.letter, word.value);
    }
    Some(values)
}

/// The firmware's own probing (M495): its Z probe has an O offset, its grid an A size.
fn firmware_probing(words: &[NcWord], letter: char) -> bool {
    has_code(words, 'M', FIRMWARE_ROUTINE) && has_letter(words, letter)
}

/// Whether a block probes a grid: G32, or the firmware's auto-leveling.
fn probes_grid(words: &[NcWord]) -> bool {
    has_code(words, 'G', GRID) || firmware_probing(words, 'A')
}

/// Whether a block touches: a straight probing move, the firmware's Z probe or its 3D probing.
fn touches(words: &[NcWord]) -> bool {
    words.iter().any(|word| word.letter == 'G' && TOUCH_CODES.contains(&word.value))
        || firmware_probing(words, 'O')
        || runs_origin_routine(words)
}

/// Blocks that continue a touch-off once one has started: further touches, setting a work offset
/// from the touch (G10 L20), mode changes, Z-only rapids (backing off, lifting) and the probe
/// indicator (M494).
fn continues_single_surface(block: &NcBlock) -> bool {
    let words = &block.words;
    if touches(words) {
        return true;
    }
    if has_code(words, 'G', 10.0) && words.iter().any(|word| word.letter == 'L' && word.value == 20.0) {
        return true;
    }
    if !words.is_empty()
        && words.iter().all(|word| word.letter == 'M' || word.letter == 'N')
        && words.iter().any(|word| word.letter == 'M' && word.value.trunc() == 494.0)
    {
        return true;
    }
    !words.is_empty()
        && words.iter().all(|word| {
            (word.letter == 'G' && [0.0, 90.0, 91.0].contains(&word.value))
                || word.letter == 'Z'
                || word.letter == 'N'
        })
}

/// The 3D probe's touch-offs, and the firmware's 3D probing, find a work origin; a touch-off that
/// probes along Z only, or the firmware's Z probe, sets a height; others touch a side.
fn single_surface_name(words: &[NcWord], tool: Option<i64>) -> &'static str {
    if tool == Some(PROBE_3D_TOOL) || runs_origin_routine(words) {
        return "3D probing";
    }
    if !firmware_probing(words, 'O') && words.iter().any(|word| word.letter == 'X' || word.letter == 'Y') {
        "X/Y probing"
    } else {
        "Z-height probing"
    }
}

/// How the Z1's probing reads in a program's sections, the wired probe's and the 3D probe's.
pub const Z1_PROBING_SECTIONS: ProbingSections = ProbingSections {
    probes_grid: |block| probes_grid(&block.words),
    single_surface: |block, tool| {
        touches(&block.words).then(|| single_surface_name(&block.words, tool).to_owned())
    },
    continues_single_surface,
    waits: |block| is_z1_wait(&block.words),
};
