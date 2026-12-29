//! The Makera Z1: its machine definition as models (the machine `machine`, its bed `bed`, the accessories made for it
//! `models`, the definition itself `definition`), and what its machine decides: its NC, firmware, probing and
//! alarms.

pub mod alarms;
pub mod bed;
pub mod definition;
pub mod diagnosis;
pub mod firmware;
pub mod machine;
pub mod makera_cam;
pub mod models;
pub mod motion;
pub mod nc_codes;
pub mod nc_grammar;
mod points;
pub mod probe_3d;
pub mod probing_nc;
pub mod program_rules;
pub mod strategies;
pub mod wired_probe;
