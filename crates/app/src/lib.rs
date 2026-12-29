//! Application state, commands, undo and async orchestration, without UI.
//!
//! [`Core`] owns the [`AppState`] on the UI thread. Widgets emit [`Command`]s; `Core::dispatch`
//! applies them, starts background work on the runtime, and `Core::pump` folds the results back
//! in. Refusals become [`Notice`]s, never errors. Only an explicit machine command moves the
//! machine, nothing retries one, and Stop is always dispatchable.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

use std::sync::Arc;
use std::time::Instant;

mod app_core;
mod availability;
mod command;
mod history;
pub mod job;
mod playback;
mod policy;
mod state;
mod wire;

pub use app_core::checklist::{
    CheckId, CheckStatus, RunCheck, RunChecklist, RunChecks, RunFix, RunIssue, checks_settled, run_checklist,
};
pub use app_core::import::NC_PROGRAMS;
pub use app_core::notifications::{MACHINE_NOTIFICATION_PREFIX, NOTIFICATION_SETTINGS_URL};
pub use app_core::run::{can_resume, keepable_tool, start_line};
pub use app_core::{Core, flow_start_ready};
pub use availability::anchors::{AnchorChange, anchor_changes, device_machine_models};
pub use availability::arrange::{ArrangeTarget, arrange_target};
pub use availability::configuration::{target_of, writable};
pub use availability::fusion::pairing;
pub use availability::pcb::{pcb_editing, pcb_operation_editable};
pub use availability::{availability, running};
pub use command::{
    ArrangeTool, Command, CommandSpec, DesignCmd, DesignItem, DeviceCmd, Dialog, DocumentId, DocumentSubject,
    FitBox, FlowCmd, HelpCmd, ImportCmd, JobCmd, Key, MachineCmd, MaterialCmd, Mode, ModelCmd, Modifiers,
    MoveAlong, NoticeId, Page, PanelId, PcbCmd, Pending, PickHit, PickHover, PickMode, PlaybackCmd,
    PrepareCmd, ProjectCmd, RelationSlot, ReportCmd, SelectMode, SelectionFilter, SetupEntity, ShellCmd,
    Shortcut, Source, ToolColumn, ToolScope, ToolTab, ToolsCmd, ToolsPendingChoice, UnsavedChoice, ViewCmd,
    ViewportId, catalog, edit_spec, spec,
};
pub use history::{History, Memento, StepId, StepInfo, UndoLibraries, Undoable};
pub use openspindle_ports::Availability;
pub use playback::{
    JobPlayback, PlanTiming, PlaybackFrame, SPEED_MAX, SPEED_MIN, machine_timing, nominal_timing,
};
pub use policy::{ApprovalId, Effect, MachineEffect, Origin, Outcome, TaskId, refused_to_others};
pub use state::{
    ANSWERED_CAPACITY, APPROVAL_CAPACITY, APPROVAL_LIFETIME, AnchorsRead, AnchorsView, Answer, AppState,
    ApprovalContext, ApprovalRequest, CONSOLE_CAPACITY, CameraView, ConfigurationOp, ConfigurationTarget,
    ConfigurationView, DesignView, DeviceView, DiagnosisView, Document, Flow, FlowOutcome, FlowPreview,
    FlowRun, FlowStart, FusionFixtureFlow, FusionSendFlow, FusionView, HeightMapView, HomePicture,
    HomePictures, ImportView, JobView, LibrariesView, LinkedFile, MachineStatus, ModelsView, NOTICE_CAPACITY,
    NOTICE_LIFETIME, Notice, NoticeLevel, NotificationPermission, PcbView, PrefsView, PrepareView,
    ReportsView, Restoring, RunApproval, RunRecord, RunSession, SendCase, SendPhase, SetupView, ShellState,
    SimulatorView, Slot, StepKind, StrategyPictures, TASK_CAPACITY, TaskRecord, TaskStatus, ToolStatus,
    ToolpathSlot, ToolsView, Touching, Underway, ViewState, ViewportState, Work, WorkView, WorkspaceState,
    model_picture_id, model_picture_parts, ready_program,
};
pub use wire::CommandError;

/// Wakes the UI thread when background work has a result (the root passes
/// `move || ctx.request_repaint()`).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Where the app reads the time from.
pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The system's monotonic clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}
