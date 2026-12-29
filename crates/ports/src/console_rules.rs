//! The machine's program rules, held to a console line before it is sent.

use crate::MachineReason;
use crate::machine::MachineSnapshot;

/// Whether a console line passes the program rules of the connected machine's definition: the rules
/// a program's lines pass, at the severity that blocks. Cheap and pure: sends nothing.
pub trait ConsoleRules: Send + Sync + std::fmt::Debug {
    /// Why `line` breaks a rule; None when it breaks none.
    fn refusal(&self, snapshot: &MachineSnapshot, line: &str) -> Option<MachineReason>;
}
