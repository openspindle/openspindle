//! The machine console's view models (P06).

use std::sync::Arc;

use openspindle_app::{Command, MachineCmd};
use openspindle_ports::{ConsoleDirection, ConsoleRules, ConsoleTone, MachineSnapshot};

use super::{EmptyVm, HeaderVm, Submit, SubmitVm};
use crate::presenter::reason_words::reason_text;

#[derive(Clone, Debug)]
pub struct ConsoleVm {
    /// "Console", with Clear (the machine keeps its lines); unavailable while nothing shows.
    pub header: HeaderVm,
    /// "No messages yet".
    pub empty: EmptyVm,
    /// Oldest first, after the last Clear; the same `Arc` while no line came in.
    pub entries: Arc<Vec<ConsoleLineVm>>,
    /// The command line's placeholder ("G0 X10 Y10").
    pub placeholder: &'static str,
    /// "Send": the line typed, as available as the machine takes a console line now.
    pub send: SubmitVm<ConsoleSend>,
}

/// Send: the line as typed, trimmed; nothing for an empty one, and nothing for a line the
/// connected machine's program rules refuse.
#[derive(Clone, Debug)]
pub struct ConsoleSend {
    pub(crate) rules: Arc<dyn ConsoleRules>,
    pub(crate) snapshot: Arc<MachineSnapshot>,
}

impl PartialEq for ConsoleSend {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rules, &other.rules) && Arc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

impl Submit for ConsoleSend {
    type Input = str;

    fn refusal(&self, line: &str) -> Option<String> {
        self.rules.refusal(&self.snapshot, line.trim()).map(|reason| reason_text(&reason.into()))
    }

    fn command(&self, line: &str) -> Option<Command> {
        let line = line.trim();
        (!line.is_empty()).then(|| Command::Machine(MachineCmd::ConsoleLine(line.to_owned())))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleLineVm {
    pub sequence: u64,
    /// The local time of day ("6:05:28 PM").
    pub time: String,
    pub direction: ConsoleDirection,
    /// "→", "←" or "•".
    pub mark: &'static str,
    pub text: String,
    /// Notes show as quiet as quiet lines.
    pub tone: ConsoleTone,
}
