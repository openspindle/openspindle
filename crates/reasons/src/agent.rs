//! Why a request from an AI agent or another client is refused, or how its approval ended.

use serde::{Deserialize, Serialize};

/// Why a request from an AI agent or another client is refused, or how its approval ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "agent", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AgentReason {
    /// "A request from this client is already waiting for approval."
    AlreadyWaiting,
    /// "Too many requests are waiting for approval."
    TooManyWaiting,
    /// "The request is no longer waiting."
    NoLongerWaiting,
    /// "The request expired: the machine changed since it was made."
    MachineChanged,
    /// "The program changed since it was asked for."
    ProgramChanged,
    Expired {
        cause: ApprovalExpiry,
    },
    RequestExpired {
        client: Option<String>,
        label: String,
        cause: ApprovalExpiry,
    },
    /// "The user is running an interactive flow."
    UserInFlow,
    /// "Only the user can quit the app."
    OnlyUserQuits,
    /// "Only the user decides about unsaved changes."
    OnlyUserUnsaved,
    /// "Only the user answers requests."
    OnlyUserAnswers,
    /// "Only the app reports the system's appearance."
    OnlyAppAppearance,
    /// "Only the user imports from Autodesk Fusion."
    OnlyUserImportsFusion,
    /// "Only the user opens this dialog."
    OnlyUserOpensDialog,
    /// "Only the user installs OpenSpindle in other apps."
    OnlyUserInstalls,
    /// "Only the user changes these settings."
    OnlyUserSettings,
    /// "Only the user edits the anchors."
    OnlyUserAnchors,
    /// "Clients other than the user cannot export files."
    NoExports,
    /// "Only the user pairs with Autodesk Fusion."
    OnlyUserPairsFusion,
    /// "Only the user updates from Autodesk Fusion."
    OnlyUserUpdatesFusion,
    /// "Only the user checks for updates."
    OnlyUserChecksUpdates,
    /// "Only the user sends or files error reports."
    OnlyUserReports,
    /// "Only the user imports or exports tool libraries."
    OnlyUserToolLibraries,
    /// "Only the user runs interactive flows."
    OnlyUserFlows,
    /// "Only the user confirms how the stock was set up on the machine."
    OnlyUserStockSetup,
    /// "Batches nest too deeply."
    BatchesTooDeep,
    /// "Clients other than the user cannot open file dialogs: give a path."
    NoDialogs,
    /// "Only the user picks for an interactive flow."
    OnlyUserPicks,
    /// "The user started an interactive flow."
    UserStartedFlow,
    /// "AI agents were turned off."
    TurnedOff,
    /// "Installed in Claude Desktop: restart Claude Desktop to load it."
    InstalledDesktop,
    /// "Installed in Claude Code."
    InstalledCode,
    /// "Only the app sends what the machine reported."
    OnlyAppMachine,
    /// "Only the app sends what pcb2gcode made."
    OnlyAppPcb2gcode,
    /// "Only the app applies an import's batch."
    OnlyAppImport,
    /// "Only the app follows the Models library."
    OnlyAppLibrary,
}

/// Why a request waiting for approval expired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalExpiry {
    MachineChanged,
    WaitedTooLong,
    ProjectChanged,
}
