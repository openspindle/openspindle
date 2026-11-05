//! Calls that may not be answered at once: started now, answered by a later poll, so a client can
//! have several in flight and a Stop never queues behind a wait.

use serde_json::Value;

use crate::calls::CallError;

/// A started call that is not answered yet, until a poll answers it or it is cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ticket(u64);

/// Hands out the tickets of one session or client, each once.
#[derive(Debug, Default)]
pub struct Tickets {
    next: u64,
}

impl Tickets {
    /// A ticket not handed out before.
    pub fn issue(&mut self) -> Ticket {
        self.next += 1;
        Ticket(self.next)
    }
}

/// What starting a call comes to: its answer now, or a ticket a later poll answers.
#[derive(Debug)]
pub enum Started {
    Done(Result<Value, CallError>),
    Pending(Ticket),
}

/// A call's answer, by its ticket.
pub type Answered = (Ticket, Result<Value, CallError>);
