//! The machine console (P06): its lines after the last Clear, made again only when one comes in
//! or the view is cleared; Clear; and the command line's Send.

use std::sync::Arc;

use openspindle_app::{AppState, Command, JobCmd, MachineCmd, availability};
use openspindle_ports::{ConsoleDirection, ConsoleEntry, ConsoleTone};

use super::action;
use crate::format::time_of_day;
use crate::vm::Availability;
use crate::vm::{ConsoleLineVm, ConsoleSend, ConsoleVm, EmptyVm, HeaderVm, SubmitVm};

/// What the lines are made from: the console's revision and the last Clear.
type MemoKey = (u64, Option<u64>);

/// The console's lines, and the revision and Clear they are for.
#[derive(Default)]
pub(super) struct ConsoleMemo(Option<(MemoKey, Arc<Vec<ConsoleLineVm>>)>);

impl ConsoleMemo {
    pub(super) fn get(&mut self, state: &AppState) -> ConsoleVm {
        let cleared = state.job.console_cleared;
        let key = (state.machine.console_revision, cleared);
        let entries = match &self.0 {
            Some((held, entries)) if *held == key => Arc::clone(entries),
            _ => {
                let shown = state
                    .machine
                    .console
                    .iter()
                    .filter(|entry| cleared.is_none_or(|last| entry.sequence > last))
                    .map(console_line)
                    .collect::<Vec<_>>();
                let entries = Arc::new(shown);
                self.0 = Some((key, Arc::clone(&entries)));
                entries
            }
        };
        let mut clear = action(state, "Clear", Command::Job(JobCmd::ClearConsole));
        if entries.is_empty() {
            clear.availability = Availability::unavailable("No messages yet");
        }
        ConsoleVm {
            header: HeaderVm::new("Console").with_action(clear),
            empty: EmptyVm::new("No messages yet"),
            entries,
            placeholder: "G0 X10 Y10",
            send: SubmitVm::new(
                "Send",
                availability(state, &Command::Machine(MachineCmd::ConsoleLine(String::new()))).into(),
                ConsoleSend {
                    rules: Arc::clone(&state.machine.console_rules),
                    snapshot: Arc::clone(&state.machine.snapshot),
                },
            ),
        }
    }
}

fn console_line(entry: &ConsoleEntry) -> ConsoleLineVm {
    let tone = match (entry.direction, entry.tone) {
        (_, ConsoleTone::Failure) => ConsoleTone::Failure,
        (ConsoleDirection::Note, _) => ConsoleTone::Quiet,
        (_, tone) => tone,
    };
    ConsoleLineVm {
        sequence: entry.sequence,
        time: time_of_day(entry.at),
        direction: entry.direction,
        mark: match entry.direction {
            ConsoleDirection::Sent => "→",
            ConsoleDirection::Received => "←",
            ConsoleDirection::Note => "•",
        },
        text: entry.text.clone(),
        tone,
    }
}
