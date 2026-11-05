//! What the app and a machine's controller say to each other: the
//! snapshot the controller publishes, the commands and requests it takes, a job's state, the
//! machine's telemetry, and the rules admission holds a request to, which decide every enabled
//! or disabled control and its reason.
//!
//! Values serialize as the contract's JSON (camelCase fields, the same enum
//! strings, null for a missing reading), so either side can read the other's. Requests a user
//! makes are checked with `validate`, which says what is wrong as the app's forms say it.
//! Nothing here does I/O.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod anchors;
pub mod assists;
pub mod command_rules;
pub mod commands;
pub mod configuration;
pub mod console;
pub mod errors;
pub mod height_map;
pub mod job;
pub mod primitives;
pub mod simulator;
pub mod snapshot;
pub mod switches;
pub mod telemetry;

/// Why a request is not one the controller takes, as the app's forms say it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub String);

impl Invalid {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Fails with `message` unless `ok`.
pub(crate) fn check(ok: bool, message: &str) -> Result<(), Invalid> {
    if ok { Ok(()) } else { Err(Invalid::new(message)) }
}
