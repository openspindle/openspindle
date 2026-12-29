//! Geometry-only NC preview. This module never sends commands to a machine.
//!
//! Coordinates and feed rates are normalized to millimetres and mm/min. Work coordinates start
//! at (0, 0, 0); machine position/offsets are not inferred, unless a machine's firmware
//! (`GCodeFirmware`) places the codes it reads its own way: machine coordinates, probing and
//! tool changes. Blocks it cannot follow are left out, so the preview is not a machining
//! verification or collision check. Lines that cannot run as written (`read_nc_block`) are left
//! out too, and reported (`unreadable`). The program's modes are the interpreter's
//! (`modal_state`), of the codes the firmware leaves to it.
//!
//! Tool numbers here are the T words' numbers as written (f64), as the keeps them.

mod arc;
mod parse;
mod preview;
mod source;
mod types;

pub use arc::{ARC_PLANES, ArcPlane, arc_plane, radius_arc_centre};
pub use parse::parse_gcode;
pub use source::{MAX_PROGRAM_LINES, RAPID_FEED, source_lines};
pub use types::{
    BlockWords, DefaultRate, FirmwareBlock, FirmwareEffect, FirmwareMove, FirmwareRates, GCodeBounds,
    GCodeFirmware, GCodeProgram, GCodeSegment, Point3, ProgramOffset, ToolStatus, UnreadableLines, Wait,
};
