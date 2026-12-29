//! The machine console.

use serde::{Deserialize, Serialize};

use crate::primitives::utf16_length;
use crate::{Invalid, check};

/// Quiet: an acknowledgement; failure: an error, alarm, halt or refusal the machine reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsoleTone {
    Plain,
    Quiet,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsoleDirection {
    Sent,
    Received,
    Note,
}

/// One line of the machine console: a command the app sent, a reply the machine sent back, or
/// the app's note (connecting, disconnecting). Status polling, transfer blocks and what the app
/// asks on its own (clock, configuration, readiness) are left out, and so are job phases; the
/// protocol trace keeps them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleEntry {
    /// Increases by one per entry, across connections.
    pub sequence: u64,
    pub at: f64,
    pub direction: ConsoleDirection,
    pub text: String,
    pub tone: ConsoleTone,
}

/// A line typed in the console, trimmed: one line of text for the machine, as typed.
pub fn validate_console_line(line: &str) -> Result<String, Invalid> {
    let trimmed = line.trim();
    check(!trimmed.is_empty(), "Type a command to send.")?;
    check(utf16_length(trimmed) <= 256, "A command is at most 256 characters.")?;
    check(!trimmed.contains(['\r', '\n']), "Send one line at a time.")?;
    Ok(trimmed.to_owned())
}
