//! The AI agents dialog (`AgentsVm`) and the header's button that opens it.

use openspindle_app::{AppState, Dialog, ShellCmd};
use openspindle_ports::host::{AgentApp, InstallState};

use super::install::install_row;
use super::{action, close, shell};
use crate::IconId;
use crate::vm::{ActionVm, AgentsVm, InstallRowVm, ToggleVm};

const ALLOW_HINT: &str = "Lets AI apps on this computer work with OpenSpindle. What they ask the machine to do waits for your approval.";

/// Whether the control channel is on (listening, or kept on by `--control`).
fn agents_on(state: &AppState) -> bool {
    state.prefs.prefs.allow_agents || state.agents.developer_override
}

/// The header's AI agents button, pressed while agents may connect.
pub(super) fn agents_button(state: &AppState) -> ActionVm {
    action(state, "AI Agents", shell(ShellCmd::OpenDialog(Dialog::Agents)))
        .with_icon(IconId::Bot)
        .with_pressed(agents_on(state))
}

pub(super) fn agents_dialog(state: &AppState) -> AgentsVm {
    let agents = &state.agents;
    let allowed = state.prefs.prefs.allow_agents;
    let allow_label = "Allow AI Agents";
    AgentsVm {
        title: "AI Agents",
        close: close(state),
        allow: ToggleVm {
            hint: Some(ALLOW_HINT.to_owned()),
            label: allow_label.into(),
            on: Some(allowed),
            action: action(state, allow_label, shell(ShellCmd::SetAllowAgents(!allowed))),
        },
        error: agents.error.clone().filter(|_| agents.listening.is_none()),
        clients: agents.clients.clone(),
        claude_desktop: app_row(state, AgentApp::ClaudeDesktop),
        claude_code: app_row(state, AgentApp::ClaudeCode),
    }
}

/// An app's row, as the host last found it; "Looking…" until it has looked. Where it is not
/// found, Copy gives what Install would write or run, to set it up by hand.
fn app_row(state: &AppState, app: AgentApp) -> InstallRowVm {
    let install = state.agents.installs.iter().find(|install| install.app == app);
    let copy = install
        .filter(|install| install.state == InstallState::NotFound && !install.target.is_empty())
        .map(|install| install.target.clone());
    let found = install.map(|install| (install.state, install.reason.as_deref()));
    install_row(state, app.label(), found, shell(ShellCmd::InstallAgent(app)), copy)
}
