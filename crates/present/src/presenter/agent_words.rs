//! Why a request from an AI agent or another client is refused, or how its approval ended, as views say it.

use openspindle_ports::{AgentReason, ApprovalExpiry};

/// A agent reason as a sentence.
pub(crate) fn agent_text(reason: &AgentReason) -> String {
    match reason {
        AgentReason::AlreadyWaiting => {
            "A request from this client is already waiting for approval.".to_owned()
        }
        AgentReason::TooManyWaiting => "Too many requests are waiting for approval.".to_owned(),
        AgentReason::NoLongerWaiting => "The request is no longer waiting.".to_owned(),
        AgentReason::MachineChanged => {
            "The request expired: the machine changed since it was made.".to_owned()
        }
        AgentReason::ProgramChanged => "The program changed since it was asked for.".to_owned(),
        AgentReason::Expired { cause } => format!("It expired: {}.", expiry(*cause)),
        AgentReason::RequestExpired { client, label, cause } => format!(
            "{}'s request ({label}) expired: {}.",
            client.as_deref().unwrap_or("a client"),
            expiry(*cause)
        ),
        AgentReason::UserInFlow => "The user is running an interactive flow.".to_owned(),
        AgentReason::OnlyUserQuits => "Only the user can quit the app.".to_owned(),
        AgentReason::OnlyUserUnsaved => "Only the user decides about unsaved changes.".to_owned(),
        AgentReason::OnlyUserAnswers => "Only the user answers requests.".to_owned(),
        AgentReason::OnlyAppAppearance => "Only the app reports the system's appearance.".to_owned(),
        AgentReason::OnlyUserImportsFusion => "Only the user imports from Autodesk Fusion.".to_owned(),
        AgentReason::OnlyUserOpensDialog => "Only the user opens this dialog.".to_owned(),
        AgentReason::OnlyUserInstalls => "Only the user installs OpenSpindle in other apps.".to_owned(),
        AgentReason::OnlyUserSettings => "Only the user changes these settings.".to_owned(),
        AgentReason::OnlyUserAnchors => "Only the user edits the anchors.".to_owned(),
        AgentReason::NoExports => "Clients other than the user cannot export files.".to_owned(),
        AgentReason::OnlyUserPairsFusion => "Only the user pairs with Autodesk Fusion.".to_owned(),
        AgentReason::OnlyUserUpdatesFusion => "Only the user updates from Autodesk Fusion.".to_owned(),
        AgentReason::OnlyUserChecksUpdates => "Only the user checks for updates.".to_owned(),
        AgentReason::OnlyUserReports => "Only the user sends or files error reports.".to_owned(),
        AgentReason::OnlyUserToolLibraries => "Only the user imports or exports tool libraries.".to_owned(),
        AgentReason::OnlyUserFlows => "Only the user runs interactive flows.".to_owned(),
        AgentReason::OnlyUserStockSetup => {
            "Only the user confirms how the stock was set up on the machine.".to_owned()
        }
        AgentReason::BatchesTooDeep => "Batches nest too deeply.".to_owned(),
        AgentReason::NoDialogs => {
            "Clients other than the user cannot open file dialogs: give a path.".to_owned()
        }
        AgentReason::OnlyUserPicks => "Only the user picks for an interactive flow.".to_owned(),
        AgentReason::UserStartedFlow => "The user started an interactive flow.".to_owned(),
        AgentReason::TurnedOff => "AI agents were turned off.".to_owned(),
        AgentReason::InstalledDesktop => {
            "Installed in Claude Desktop: restart Claude Desktop to load it.".to_owned()
        }
        AgentReason::InstalledCode => "Installed in Claude Code.".to_owned(),
        AgentReason::OnlyAppMachine => "Only the app sends what the machine reported.".to_owned(),
        AgentReason::OnlyAppPcb2gcode => "Only the app sends what pcb2gcode made.".to_owned(),
        AgentReason::OnlyAppImport => "Only the app applies an import's batch.".to_owned(),
        AgentReason::OnlyAppLibrary => "Only the app follows the Models library.".to_owned(),
    }
}

/// Why a request expired, as the sentence about it goes on.
fn expiry(cause: ApprovalExpiry) -> &'static str {
    match cause {
        ApprovalExpiry::MachineChanged => "the machine changed",
        ApprovalExpiry::WaitedTooLong => "it waited too long",
        ApprovalExpiry::ProjectChanged => "the project changed",
    }
}
