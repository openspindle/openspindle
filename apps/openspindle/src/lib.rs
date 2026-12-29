//! What every run of the app is composed of (`compose`) and where it finds its data and assets
//! (`paths`): for the window (main.rs), the headless session (`openspindle-automation`) and the
//! drive example.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

pub mod compose;
pub mod paths;

/// A reason as the user's views say it: what an automation client is shown.
pub use openspindle_present::reason_text;
