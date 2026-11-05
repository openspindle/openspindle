//! A headless [`Session`] for agents and scripts: the app's [`openspindle_app::Core`] without a
//! window, on the app's composition (`openspindle::compose`), answering one client's calls (`commands.list`,
//! `command.run`, `inspect`, `wait`; see `openspindle_control::calls`).
//!
//! Commands run with `Core::execute` as `Origin::Agent`: an agent dispatches exactly what a
//! button dispatches, the app refuses what only the user may do, and machine commands wait for
//! the user's approval. Stop is never held. The running app serves the same calls on its control
//! channel (`openspindle_control::server`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod session;

pub use openspindle_control::calls::{CallError, ErrorCode, METHODS};
pub use openspindle_control::{Answered, Started, Ticket};
pub use session::Session;
