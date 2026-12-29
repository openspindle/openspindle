//! The machine controller (`core`) and its firmware adapters (`firmware`),
//! UI-free: one connection to one machine, admission, commands, jobs and reads, publishing the
//! contract's snapshots (`openspindle-machine-contract`). Host capabilities (sockets, clock,
//! timers) come through `core::ports`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod core;
pub mod firmware;
mod sim;
