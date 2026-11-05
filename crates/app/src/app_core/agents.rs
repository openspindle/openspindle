//! AI agents: the setting that lets them reach the app, the control channel's state as the host
//! reports it, and installing OpenSpindle in AI apps. The root starts and stops the channel from
//! the setting; nothing here moves the machine.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::prefs::PrefField;
use super::*;
use openspindle_ports::AgentReason;
use openspindle_ports::HostError;
use openspindle_ports::host::{AgentApp, AgentsStatus};

/// Why an agent's request stopped waiting when the user turned agents off.
pub(crate) const AGENTS_TURNED_OFF: AgentReason = AgentReason::TurnedOff;

impl Core {
    /// Follows the host's agents status, from a task on the runtime.
    pub(super) fn start_agents(&mut self) {
        let agents = self.services.agents.clone();
        let inbox = self.inbox.clone();
        self.forwarders.push(self.spawn(async move {
            let mut status = agents.status();
            status.mark_changed();
            while status.changed().await.is_ok() {
                let now = status.borrow_and_update().clone();
                inbox.post(Event::Done(Box::new(move |core| core.agents_status(now)))).await;
            }
        }));
    }

    fn agents_status(&mut self, status: AgentsStatus) {
        self.state.agents = status;
    }

    /// Whether agents may reach the app. Turning them off ends every agent request still waiting
    /// for approval; nothing already running is touched, and Stop stays the user's. Turning them
    /// on approves nothing.
    pub(super) fn set_allow_agents(&mut self, on: bool) {
        if !on {
            self.end_agent_requests(AGENTS_TURNED_OFF, |_| true);
        }
        if self.state.prefs.prefs.allow_agents == on {
            return;
        }
        self.state.prefs.prefs.allow_agents = on;
        self.prefs_changed(PrefField::AllowAgents);
    }

    /// Ends the agents' requests still waiting for approval that `which` picks, for `reason`;
    /// the others keep waiting.
    pub(super) fn end_agent_requests(
        &mut self,
        reason: AgentReason,
        which: impl Fn(&ApprovalRequest) -> bool,
    ) {
        let (agents, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.state.approvals)
            .into_iter()
            .partition(|request| matches!(request.origin, Origin::Agent { .. }) && which(request));
        self.state.approvals = others.into_iter().collect();
        if !agents.is_empty() {
            log::info!("{reason:?}: {} waiting request(s) ended.", agents.len());
        }
        for request in agents {
            self.record_answer(request.id, Answer::Expired(reason.clone().into()));
        }
    }

    /// Looks again for the AI apps and what is installed in them.
    pub(super) fn refresh_agents(&mut self) {
        let agents = self.services.agents.clone();
        self.spawn(async move {
            if let Err(error) = agents.refresh().await {
                log::warn!("Looking for AI apps failed: {error}");
            }
        });
    }

    /// Installs OpenSpindle in `app` as its row in the Agents dialog says, once.
    /// Installs OpenSpindle in `app`, allowing AI agents first where they are not yet: the user
    /// installing one is the user letting it in.
    pub(super) fn install_agent(&mut self, app: AgentApp) {
        if !self.state.prefs.prefs.allow_agents && !self.state.agents.developer_override {
            self.set_allow_agents(true);
        }
        let agents = self.services.agents.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task(&format!("Install in {}", app.label()));
        self.spawn(async move {
            let result = agents.install(app).await;
            inbox.post(Event::Done(Box::new(move |core| core.agent_installed(task, app, result)))).await;
        });
    }

    fn agent_installed(&mut self, task: TaskId, app: AgentApp, result: Result<(), HostError>) {
        match result {
            Ok(()) => {
                self.finish_task(task, TaskStatus::Succeeded);
                let message = match app {
                    AgentApp::ClaudeDesktop => AgentReason::InstalledDesktop,
                    AgentApp::ClaudeCode => AgentReason::InstalledCode,
                };
                self.notice(NoticeLevel::Info, message);
            }
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.to_string().into()));
                self.notice(NoticeLevel::Error, format!("Could not install in {}: {error}", app.label()));
            }
        }
        self.refresh_agents();
    }
}
