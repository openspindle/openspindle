//! The machine controller (core/): the only owner of the machine connection.

pub mod abort;
pub mod admission;
pub mod controller;
pub mod discovery;
pub mod errors;
pub mod handle;
pub mod job_execution;
pub mod operations;
pub mod parted_completion;
pub mod ports;
pub mod session;
pub mod telemetry_store;
pub mod trace;
