//! The workspace domain. Pure: no I/O, no clock but what callers pass.
//!
//! Values are serde types with a `validate` that says what is wrong.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// A directory's main file repeats the directory's name (setup/setup).
#![allow(clippy::module_inception)]

pub mod anchors;
pub mod compile;
pub mod design_rules;
pub mod diagnosis;
pub mod diagnostics;
pub mod file_link;
pub mod firmware;
pub mod geometry;
pub mod import;
pub mod machines;
pub mod materials;
pub mod models;
pub mod motion;
pub mod nc;
pub mod operations;
pub mod pcb;
pub mod post_processing;
pub mod primitives;
pub mod probing;
pub mod rules;
pub mod setup;
pub mod stock;
pub mod tools;
pub mod workspace;
