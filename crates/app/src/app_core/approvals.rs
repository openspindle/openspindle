//! Requests from other clients that wait for the user's approval.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::MachineReason;
use openspindle_ports::{AgentReason, ApprovalExpiry};

impl Core {
    /// Queues a machine command from another client for the user's approval.
    pub(super) fn request_approval(&mut self, cmd: Command, origin: Origin) -> Outcome {
        let available = availability(&self.state, &cmd);
        if !available.allowed {
            return Outcome::Refused {
                reason: available.reason.unwrap_or_else(|| MachineReason::NotAvailable.into()),
            };
        }
        let client = origin.client();
        if self.state.approvals.iter().any(|request| request.origin.client() == client) {
            return Outcome::Refused { reason: AgentReason::AlreadyWaiting.into() };
        }
        if self.state.approvals.len() >= APPROVAL_CAPACITY {
            return Outcome::Refused { reason: AgentReason::TooManyWaiting.into() };
        }
        let id = ApprovalId(self.next_approval);
        self.next_approval += 1;
        let context = ApprovalContext::of(&self.state, &cmd);
        let label = cmd.label();
        let made_at = self.clock.now();
        self.state.approvals.push_back(ApprovalRequest { id, origin, command: cmd, label, context, made_at });
        // Wake the UI when it would expire, so it goes even if nothing else happens.
        let waker = self.waker.clone();
        self.spawn(async move {
            tokio::time::sleep(APPROVAL_LIFETIME + Duration::from_millis(100)).await;
            waker();
        });
        self.bump();
        Outcome::NeedsApproval { request: id }
    }

    /// The user's answer to a request. An approved request runs once, as the user's own command,
    /// unless the machine, or for Run the program, changed since it was made.
    pub(super) fn answer(&mut self, id: ApprovalId, approve: bool) -> Outcome {
        let Some(index) = self.state.approvals.iter().position(|request| request.id == id) else {
            let reason = AgentReason::NoLongerWaiting;
            self.notice(NoticeLevel::Warning, reason.clone());
            self.bump();
            return Outcome::Refused { reason: reason.into() };
        };
        let Some(request) = self.state.approvals.remove(index) else {
            return Outcome::Refused { reason: AgentReason::NoLongerWaiting.into() };
        };
        if !approve {
            self.record_answer(id, Answer::Denied);
            return Outcome::Applied { step: None, revision: self.bump() };
        }
        let changed = if !request.context.machine_matches(&self.state.machine.snapshot) {
            Some(AgentReason::MachineChanged)
        } else if matches!(request.command, Command::Machine(MachineCmd::Run))
            && ready_program(&self.state) != request.context.run
        {
            Some(AgentReason::ProgramChanged)
        } else {
            None
        };
        if let Some(reason) = changed {
            self.record_answer(id, Answer::Expired(reason.clone().into()));
            self.notice(NoticeLevel::Warning, reason.clone());
            self.bump();
            return Outcome::Refused { reason: reason.into() };
        }
        let outcome = self.execute(request.command, Origin::User);
        self.record_answer(id, Answer::Approved(outcome.clone()));
        outcome
    }

    pub(super) fn record_answer(&mut self, id: ApprovalId, answer: Answer) {
        let answered = &mut self.state.answered;
        answered.push_back((id, answer));
        while answered.len() > ANSWERED_CAPACITY {
            answered.pop_front();
        }
    }

    /// Drops the waiting requests that no longer apply (`expire_approvals`). True when one was.
    pub(super) fn expire_waiting(&mut self) -> bool {
        let waiting = self.state.approvals.len();
        self.expire_approvals(false);
        self.state.approvals.len() != waiting
    }

    /// Drops the requests that no longer apply: the machine changed under them, they waited too
    /// long, or (for Run, on any document change) the program may have changed.
    pub(super) fn expire_approvals(&mut self, document_changed: bool) {
        if self.state.approvals.is_empty() {
            return;
        }
        let now = self.clock.now();
        let snapshot = self.state.machine.snapshot.clone();
        let requests = std::mem::take(&mut self.state.approvals);
        for request in requests {
            let cause = if !request.context.machine_matches(&snapshot) {
                Some(ApprovalExpiry::MachineChanged)
            } else if now.saturating_duration_since(request.made_at) > APPROVAL_LIFETIME {
                Some(ApprovalExpiry::WaitedTooLong)
            } else if matches!(request.command, Command::Machine(MachineCmd::Run))
                && (document_changed || ready_program(&self.state) != request.context.run)
            {
                Some(ApprovalExpiry::ProjectChanged)
            } else {
                None
            };
            match cause {
                None => self.state.approvals.push_back(request),
                Some(cause) => {
                    let client = request.origin.label().map(str::to_owned);
                    self.record_answer(request.id, Answer::Expired(AgentReason::Expired { cause }.into()));
                    let label = request.label.to_string();
                    self.notice(NoticeLevel::Info, AgentReason::RequestExpired { client, label, cause });
                }
            }
        }
    }
}
