//! Who asks for a command, what it does, and what came of it: the types `Core::execute` answers
//! with, and the policy that decides what other clients than the user may do.

use openspindle_ports::AgentReason;
use openspindle_ports::Edit;
use openspindle_ports::Reason;
use openspindle_ports::composition::OccurrenceEdit;
use serde::{Deserialize, Serialize};

use crate::command::{
    Command, DeviceCmd, Dialog, FlowCmd, HelpCmd, ImportCmd, JobCmd, ModelCmd, PcbCmd, PickMode, PrepareCmd,
    ProjectCmd, ShellCmd, ToolsCmd, UnsavedChoice, edit_spec,
};
use crate::history::StepId;
use crate::state::AppState;

/// Who asked for a command.
///
/// Never read from a client: the control channel sets it from the authenticated connection,
/// so it is serialised for reports only (no `Deserialize`, no schema).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Origin {
    /// The person at the app: its menus, shortcuts, buttons, and the requests they approve.
    #[default]
    User,
    /// An automation client, by the name it connected with.
    Agent { client: String },
    /// A script the user runs.
    Script,
}

impl Origin {
    pub fn is_user(&self) -> bool {
        matches!(self, Self::User)
    }

    /// How an undo label names it: nothing for the user.
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::User => None,
            Self::Agent { client } => Some(client),
            Self::Script => Some("script"),
        }
    }

    /// Who an approval request is kept for: at most one pending each.
    pub(crate) fn client(&self) -> String {
        match self {
            Self::User => "user".to_owned(),
            Self::Agent { client } => client.clone(),
            Self::Script => "script".to_owned(),
        }
    }
}

/// A background task a command started (an open, a save, a file dialog, a machine request).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(pub u64);

/// A request waiting for the user's approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ApprovalId(pub u64);

/// What came of a command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    /// It is done: `step` is the undo step that holds it (None when it is no step), `revision`
    /// the state's revision after it.
    Applied { step: Option<StepId>, revision: u64 },
    /// Nothing happened, for `reason`.
    Refused { reason: Reason },
    /// It runs in the background; `AppState::tasks` says how it ended. `revision` is the
    /// state's revision after it was dispatched.
    Started { task: TaskId, revision: u64 },
    /// It waits for the user to approve it (`AppState::approvals`).
    NeedsApproval { request: ApprovalId },
}

/// What a machine command does to the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MachineEffect {
    /// Moves an axis or changes where work offset is (jog, home, go to, set work, zero, console).
    Motion,
    Spindle,
    /// Runs a program.
    Run,
    /// Changes the machine's settings or state (reset, unlock, light).
    Settings,
    Connect,
}

/// What a command does, which the policy for clients other than the user decides from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "machine", rename_all = "camelCase")]
pub enum Effect {
    /// Changes nothing (finding devices).
    Read,
    /// Changes only how the app shows things.
    View,
    /// Changes the project, undoably.
    Edit,
    /// Reads or writes project files, or replaces the project.
    File,
    /// Stops the machine: always allowed, for every client.
    Stop,
    Machine(MachineEffect),
}

impl Effect {
    /// Changes nothing but the view.
    pub fn is_read_only(self) -> bool {
        matches!(self, Self::Read | Self::View)
    }
}

/// Why the app refuses `cmd` to anyone but the user, before availability; None when other
/// origins may send it. Clients may read it to explain a refusal; `Core::execute` stays the
/// only gate.
pub fn refused_to_others(state: &AppState, cmd: &Command) -> Option<AgentReason> {
    let no_file = state.workspace.file.is_none();
    match cmd {
        // While the user runs an interactive flow, the machine is theirs alone; Stop (its own
        // effect), reads and the rest stay as they are.
        _ if state.prepare.flow.is_some() && matches!(cmd.effect(), Effect::Machine(_)) => {
            Some(AgentReason::UserInFlow)
        }
        // What a flow moves to and what it probes are the user's picks alone: a picked point
        // feeds the user's Move, a reference what their run probes. What a probing probes is
        // picked for by others only outside a flow.
        Command::Prepare(PrepareCmd::Pick(Some(PickMode::Flow { .. }))) => Some(FLOW_PICKS),
        Command::Prepare(PrepareCmd::Pick(Some(PickMode::Datum { .. }))) if state.prepare.flow.is_some() => {
            Some(FLOW_PICKS)
        }
        Command::Prepare(PrepareCmd::PickAt { .. })
            if state.prepare.flow.is_some()
                && matches!(state.prepare.picking, Some(PickMode::Flow { .. } | PickMode::Datum { .. })) =>
        {
            Some(FLOW_PICKS)
        }
        Command::Project(ProjectCmd::Open(None) | ProjectCmd::SaveAs(None)) => Some(NO_DIALOGS),
        Command::Project(ProjectCmd::Save) if no_file => Some(NO_DIALOGS),
        Command::Shell(ShellCmd::RequestClose | ShellCmd::ConfirmQuit) => Some(AgentReason::OnlyUserQuits),
        Command::Shell(ShellCmd::Unsaved(UnsavedChoice::Save(None))) if no_file => Some(NO_DIALOGS),
        Command::Shell(ShellCmd::Unsaved(_)) => Some(AgentReason::OnlyUserUnsaved),
        Command::Shell(ShellCmd::Approve(_) | ShellCmd::Deny(_)) => Some(AgentReason::OnlyUserAnswers),
        Command::Shell(ShellCmd::SystemTheme(_)) => Some(AgentReason::OnlyAppAppearance),
        // Only Core opens it, for a send the add-in confirmed.
        Command::Shell(ShellCmd::OpenDialog(Dialog::FusionSend(_))) => {
            Some(AgentReason::OnlyUserImportsFusion)
        }
        Command::Shell(ShellCmd::OpenDialog(dialog)) if dialog.is_user_only() => {
            Some(AgentReason::OnlyUserOpensDialog)
        }
        Command::Shell(ShellCmd::InstallAgent(_) | ShellCmd::InstallFusionAddIn) => {
            Some(AgentReason::OnlyUserInstalls)
        }
        Command::Shell(
            ShellCmd::SetDiagnostics(_) | ShellCmd::SetAllowAgents(_) | ShellCmd::OpenNotificationSettings,
        )
        | Command::Device(DeviceCmd::Simulator(_) | DeviceCmd::SimulatorSpeed(_) | DeviceCmd::WorkLight(_))
        | Command::Pcb(PcbCmd::SetExecutable(_) | PcbCmd::ChooseExecutable) => {
            Some(AgentReason::OnlyUserSettings)
        }
        Command::Pcb(PcbCmd::ChooseTool { .. }) => Some(AgentReason::OnlyUserOpensDialog),
        Command::Device(
            DeviceCmd::AnchorsEdit(_) | DeviceCmd::AnchorDraft { .. } | DeviceCmd::ProbeAnchor,
        )
        | Command::Job(JobCmd::SaveAnchorChoice(_) | JobCmd::SaveAnchorFollow(_)) => {
            Some(AgentReason::OnlyUserAnchors)
        }
        Command::Job(JobCmd::KeepTool(_) | JobCmd::StartLine(_) | JobCmd::ResumeFrom(_)) => {
            Some(AgentReason::OnlyUserSettings)
        }
        Command::Edit(edit) => refused_edit(edit, 0),
        Command::Import(ImportCmd::Files(None) | ImportCmd::PartModel { path: None, .. })
        | Command::Model(ModelCmd::Add(None) | ModelCmd::Mesh { path: None, .. })
        | Command::Pcb(
            PcbCmd::Files { paths: None, .. } | PcbCmd::Kicad { .. } | PcbCmd::Replace { path: None, .. },
        )
        | Command::Help(HelpCmd::ExportProtocolTrace(None) | HelpCmd::ExportLog(None)) => Some(NO_DIALOGS),
        // Files anywhere the path says: refused until the control channel confines file roots.
        Command::Help(HelpCmd::ExportProtocolTrace(_) | HelpCmd::ExportLog(_)) => {
            Some(AgentReason::NoExports)
        }
        Command::Import(
            ImportCmd::FusionPair { .. } | ImportCmd::FusionDismissPairing | ImportCmd::FusionDisconnect,
        ) => Some(AgentReason::OnlyUserPairsFusion),
        // It pulls data in from another application, as the other file imports do.
        Command::Import(
            ImportCmd::FusionImportDocument(_)
            | ImportCmd::FusionSendOffered(_)
            | ImportCmd::FusionSendConfirm(_)
            | ImportCmd::FusionSendDismiss(_),
        ) => Some(AgentReason::OnlyUserImportsFusion),
        // It has the user's running Autodesk Fusion send setups again.
        Command::Import(ImportCmd::FusionUpdate { .. }) => Some(AgentReason::OnlyUserUpdatesFusion),
        Command::Help(HelpCmd::CheckForUpdates) => Some(AgentReason::OnlyUserChecksUpdates),
        Command::Report(_) => Some(AgentReason::OnlyUserReports),
        Command::Tools(ToolsCmd::Import(_) | ToolsCmd::Export(_)) => Some(AgentReason::OnlyUserToolLibraries),
        // Agents keep their own path to a run: a setup's program from Job, with approval.
        Command::Flow(
            FlowCmd::Start(_)
            | FlowCmd::Next
            | FlowCmd::Back
            | FlowCmd::Cancel
            | FlowCmd::Choose(_)
            | FlowCmd::Value { .. }
            | FlowCmd::StoreAs(_)
            | FlowCmd::SetWorkOffset(_)
            | FlowCmd::GoToPicked { .. }
            | FlowCmd::DropPicked
            | FlowCmd::PickStart
            | FlowCmd::Run,
        ) => Some(AgentReason::OnlyUserFlows),
        _ => None,
    }
}

/// How deep batches may nest in a command from another client.
const BATCH_DEPTH: usize = 4;

/// Why a client other than the user may not send `edit`, nested batches included: a batch is
/// refused for the first edit in it that is.
fn refused_edit(edit: &Edit, depth: usize) -> Option<AgentReason> {
    if let Some(reason) = edit_spec(edit).source.refused_to_others() {
        return Some(reason);
    }
    match edit {
        // It vouches for a physical setup no agent can see, and lifts the uncertain-origin flag
        // before a run.
        Edit::Occurrence { edit, .. } if matches!(**edit, OccurrenceEdit::Certainty { .. }) => {
            Some(AgentReason::OnlyUserStockSetup)
        }
        Edit::Batch { .. } if depth >= BATCH_DEPTH => Some(AgentReason::BatchesTooDeep),
        Edit::Batch { edits } => edits.iter().find_map(|edit| refused_edit(edit, depth + 1)),
        _ => None,
    }
}

const NO_DIALOGS: AgentReason = AgentReason::NoDialogs;
/// Why an agent may not pick for the user's interactive flow.
const FLOW_PICKS: AgentReason = AgentReason::OnlyUserPicks;
