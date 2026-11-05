//! NC as OpenSpindle reads and writes it: the lexer (`block`), the codes, the interpreter
//! (`gcode`, `modal_state`) and the events a program raises, a program's lines as rules read
//! them, the typed line writer (`writer`), the glossary, and numbers as NC words write them.
//! Pure: text in, values out.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod block;
pub mod codes;
pub mod events;
pub mod gcode;
pub mod glossary;
pub mod modal_state;
pub mod numbers;
pub mod program_lines;
pub mod writer;
