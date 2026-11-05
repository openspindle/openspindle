//! What automation clients call, and how they reach the running app.
//!
//! - [`calls`] answers the calls (`commands.list`, `command.run`, `inspect`, `wait`) against the
//!   app's core, as a given origin. A headless session and the control channel both use it.
//! - [`ControlServer`] is the channel the app serves when the user turns it on: a loopback
//!   listener, a token file only the user can read, and each connection's origin set from the
//!   client name it said hello with, never from a call. Calls are answered on the UI thread.
//! - [`Client`] is the other end, for tools such as `openspindle-mcp --attach`, with several calls
//!   in flight: a call is [`Started`] and a later poll answers it by its [`Ticket`].
//!
//! Machine commands from a client wait for the user's approval in the app; Stop never does.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod agents;
pub mod calls;
mod client;
mod endpoint;
mod pending;
mod server;
mod wire;
mod worded;

pub use agents::{
    AgentsHub, Setup as AgentsSetup, claude_code_command_line, claude_code_install, claude_desktop_dir,
    claude_desktop_entry, claude_desktop_install, install_claude_code, install_claude_desktop,
};
pub use client::{Client, ClientError};
pub use endpoint::{ENDPOINT_FILE, Endpoint};
pub use pending::{Answered, Started, Ticket, Tickets};
pub use server::ControlServer;
