//! The command table: one row for each command id, with its label, effect, menu, shortcut, who
//! sends it and where its payload goes. `Command::spec`, `edit_spec` and the catalog all come
//! from it, so a variant without a row does not compile.

use openspindle_ports::AgentReason;
use openspindle_ports::{Edit, MachineCommand};

use super::{
    Command, DeviceCmd, Dialog, DocumentSubject, FlowCmd, HelpCmd, ImportCmd, JobCmd, Key, MachineCmd,
    MaterialCmd, ModelCmd, Page, PcbCmd, PlaybackCmd, PrepareCmd, ProjectCmd, ReportCmd, ShellCmd, Shortcut,
    ToolsCmd, ViewCmd,
};
use crate::policy::{Effect, MachineEffect};

/// A command id's label, shortcut, menu, effect, source and route.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: Option<Shortcut>,
    /// The menu it is listed in.
    pub menu: Option<&'static str>,
    /// What every command with this id does.
    pub effect: Effect,
    /// Who makes it.
    pub source: Source,
    pub(crate) route: Route,
}

impl CommandSpec {
    /// The command it stands for without a payload (what its shortcut or menu item dispatches).
    /// `None` for commands that need a value first, such as a path or a viewport.
    pub fn command(&self) -> Option<Command> {
        match self.route {
            Route::Unit(command) | Route::Tagged { bare: Some(command), .. } => Some(command()),
            Route::Tagged { bare: None, .. } | Route::Machine(_) | Route::Top(_) => None,
        }
    }
}

/// Who makes a command, which decides who may send it and, for an edit, whether it is an undo
/// step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The user's, or another client's as the policy allows: an edit is an undo step.
    User,
    /// Which setup is selected: anyone's; noted, not an undo step.
    Selection,
    /// What the connected machine reported, which the app keeps after its reads: noted.
    Machine,
    /// What the connected machine reports, which the project follows: noted, and a project
    /// without unsaved changes stays without them.
    Follow,
    /// What pcb2gcode made: noted.
    Pcb2gcode,
    /// The Models library's models, which the project's copies follow: noted, and a project
    /// without unsaved changes stays without them.
    Library,
    /// An import's batch as the planner built it: an undo step.
    Import,
}

impl Source {
    /// Whether an edit is noted rather than an undo step: it outlasts undo and redo, replayed on
    /// what they restore.
    pub fn is_noted(self) -> bool {
        match self {
            Self::Selection | Self::Machine | Self::Follow | Self::Pcb2gcode | Self::Library => true,
            Self::User | Self::Import => false,
        }
    }

    /// Why a client other than the user may not send it; None when it may.
    pub fn refused_to_others(self) -> Option<AgentReason> {
        match self {
            Self::User | Self::Selection => None,
            Self::Machine | Self::Follow => Some(AgentReason::OnlyAppMachine),
            Self::Pcb2gcode => Some(AgentReason::OnlyAppPcb2gcode),
            Self::Import => Some(AgentReason::OnlyAppImport),
            Self::Library => Some(AgentReason::OnlyAppLibrary),
        }
    }
}

/// Where an id's payload goes in the serialised `Command`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Route {
    /// A command without a payload.
    Unit(fn() -> Command),
    /// The content of a family's variant: `{"type": family, "value": {"type": tag, "value": …}}`.
    /// `bare` is what the id dispatches without a payload.
    Tagged { family: &'static str, tag: &'static str, bare: Option<fn() -> Command> },
    /// A manual machine command: its fields, with `type` set to the tag.
    Machine(&'static str),
    /// The content of a variant of `Command` itself (`{"type": tag, "value": …}`).
    Top(&'static str),
}

macro_rules! opt {
    () => {
        None
    };
    ($value:expr) => {
        Some($value)
    };
}

macro_rules! source {
    () => {
        Source::User
    };
    ($source:ident) => {
        Source::$source
    };
}

macro_rules! effect {
    (Read) => {
        Effect::Read
    };
    (View) => {
        Effect::View
    };
    (Edit) => {
        Effect::Edit
    };
    (File) => {
        Effect::File
    };
    (Stop) => {
        Effect::Stop
    };
    ($machine:ident) => {
        Effect::Machine(MachineEffect::$machine)
    };
}

macro_rules! route {
    (unit [$($command:tt)+]) => {
        Route::Unit(|| $($command)+)
    };
    (tagged($family:literal, $tag:literal) [$($pattern:tt)+]) => {
        Route::Tagged { family: $family, tag: $tag, bare: None }
    };
    (tagged($family:literal, $tag:literal, $($bare:tt)+) [$($pattern:tt)+]) => {
        Route::Tagged { family: $family, tag: $tag, bare: Some(|| $($bare)+) }
    };
    (machine($tag:literal) [$($pattern:tt)+]) => {
        Route::Machine($tag)
    };
    (top($tag:literal) [$($pattern:tt)+]) => {
        Route::Top($tag)
    };
}

/// The table. A command row is `[pattern] id, label, effect, route` with an optional menu and
/// shortcut; a `unit` row's pattern is its command. An edit row is `Variant id, label, tag` with
/// an optional source. Rows match in order, and menus list their rows in order.
macro_rules! table {
    (
        commands {
            $(
                [$($pattern:tt)+] $id:literal, $label:literal, $effect:ident,
                $route:ident $(($($arg:tt)*))? $(, menu $menu:ident)? $(, key $key:expr)?;
            )*
        }
        edits {
            $( $variant:ident $edit_id:literal, $edit_label:literal, $tag:literal $(, $source:ident)?; )*
        }
    ) => {
        impl Command {
            /// The command's row of the table.
            pub fn spec(&self) -> &'static CommandSpec {
                match self {
                    Command::Edit(edit) => edit_spec(edit),
                    $(
                        $($pattern)+ => {
                            static SPEC: CommandSpec = CommandSpec {
                                id: $id,
                                label: $label,
                                shortcut: opt!($($key)?),
                                menu: opt!($(stringify!($menu))?),
                                effect: effect!($effect),
                                source: Source::User,
                                route: route!($route $(($($arg)*))? [$($pattern)+]),
                            };
                            &SPEC
                        }
                    )*
                }
            }
        }

        /// The edit's row of the table.
        pub fn edit_spec(edit: &Edit) -> &'static CommandSpec {
            match edit {
                $(
                    Edit::$variant { .. } => {
                        static SPEC: CommandSpec = CommandSpec {
                            id: $edit_id,
                            label: $edit_label,
                            shortcut: None,
                            menu: None,
                            effect: Effect::Edit,
                            source: source!($($source)?),
                            route: Route::Tagged { family: "edit", tag: $tag, bare: None },
                        };
                        &SPEC
                    }
                )*
            }
        }

        static CATALOG: &[CommandSpec] = &[
            $(
                CommandSpec {
                    id: $id,
                    label: $label,
                    shortcut: opt!($($key)?),
                    menu: opt!($(stringify!($menu))?),
                    effect: effect!($effect),
                    source: Source::User,
                    route: route!($route $(($($arg)*))? [$($pattern)+]),
                },
            )*
            $(
                CommandSpec {
                    id: $edit_id,
                    label: $edit_label,
                    shortcut: None,
                    menu: None,
                    effect: Effect::Edit,
                    source: source!($($source)?),
                    route: Route::Tagged { family: "edit", tag: $tag, bare: None },
                },
            )*
        ];
    };
}

const fn command(key: char) -> Shortcut {
    Shortcut::command(Key::Char(key))
}

const fn command_shift(key: char) -> Shortcut {
    Shortcut::command_shift(Key::Char(key))
}

table! {
    commands {
        // File
        [Command::Project(ProjectCmd::New)] "project.new", "New Project", File, unit, menu File, key command('N');
        [Command::Project(ProjectCmd::Open(_))] "project.open", "Open…", File,
            tagged("project", "open", Command::Project(ProjectCmd::Open(None))), menu File, key command('O');
        [Command::Import(ImportCmd::Files(_))] "import.files", "Import NC Files…", File,
            tagged("import", "files", Command::Import(ImportCmd::Files(None))), menu File, key command_shift('O');
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Fusion))] "shell.fusion", "Connect Autodesk Fusion…", View, unit,
            menu File;
        [Command::Project(ProjectCmd::Save)] "project.save", "Save", File, unit, menu File, key command('S');
        [Command::Project(ProjectCmd::SaveAs(_))] "project.saveAs", "Save As…", File,
            tagged("project", "saveAs", Command::Project(ProjectCmd::SaveAs(None))), menu File,
            key command_shift('S');
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Settings))] "shell.settings", "Settings…", View, unit,
            menu File, key command(',');
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Agents))] "shell.agents", "AI Agents…", View, unit, menu File;
        [Command::Shell(ShellCmd::RequestClose)] "shell.close", "Quit", File, unit, menu File;

        // Edit
        [Command::Undo] "edit.undo", "Undo", Edit, unit, menu Edit, key command('Z');
        [Command::Redo] "edit.redo", "Redo", Edit, unit, menu Edit, key command_shift('Z');
        [Command::UndoStep(_)] "edit.undoStep", "Undo", Edit, top("undoStep");

        // View
        [Command::Shell(ShellCmd::SetPage(Page::Home))] "shell.page.home", "Home", View, unit, menu View,
            key command('1');
        [Command::Shell(ShellCmd::OpenDocument(DocumentSubject::Project))] "shell.project", "Project", View, unit,
            menu View, key command('2');
        [Command::Shell(ShellCmd::SetPage(Page::Job))] "shell.page.job", "Job", View, unit, menu View,
            key command('3');
        [Command::Shell(ShellCmd::SetPage(Page::Device))] "shell.page.device", "Machine", View, unit, menu View,
            key command('4');
        [Command::View(ViewCmd::Fit { .. })] "view.fit", "Zoom to Fit", View, tagged("view", "fit"), menu View;
        [Command::View(ViewCmd::Preset { .. })] "view.preset", "Standard View", View, tagged("view", "preset"),
            menu View;
        [Command::View(ViewCmd::Zoom { .. })] "view.zoom", "Zoom", View, tagged("view", "zoom");
        [Command::View(ViewCmd::ShowRapids(_))] "view.showRapids", "Show Rapids", View,
            tagged("view", "showRapids"), menu View;
        [Command::View(ViewCmd::ShowGrid(_))] "view.showGrid", "Show Grid", View, tagged("view", "showGrid"),
            menu View;
        [Command::View(ViewCmd::Visibility(_))] "view.visibility", "Visibility", View,
            tagged("view", "visibility"), menu View;
        [Command::View(ViewCmd::VisualStyle(_))] "view.visualStyle", "Visual Style", View,
            tagged("view", "visualStyle"), menu View;
        [Command::View(ViewCmd::Projection(_))] "view.projection", "Camera Projection", View,
            tagged("view", "projection"), menu View;
        [Command::View(ViewCmd::SelectionFilter(_))] "view.selectionFilter", "Selection Filters", View,
            tagged("view", "selectionFilter");
        [Command::View(ViewCmd::SetHidden { .. })] "view.hidden", "Show/Hide", View, tagged("view", "setHidden");
        [Command::View(ViewCmd::Camera { .. })] "view.camera", "Camera", View, tagged("view", "camera");
        [Command::View(ViewCmd::Resized { .. })] "view.resized", "Viewport Size", View, tagged("view", "resized");
        [Command::View(ViewCmd::Hover { .. })] "view.hover", "Hover", View, tagged("view", "hover");
        [Command::View(ViewCmd::Highlight(_))] "view.highlight", "Highlight", View, tagged("view", "highlight");
        [Command::Shell(ShellCmd::OpenDialog(Dialog::ToolLibrary))] "shell.toolLibrary", "Tool Library…", View,
            unit, menu Library;
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Models(None)))] "shell.models", "Models…", View, unit,
            menu Library;

        // Shell
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Connect))] "shell.connect", "Connect…", View, unit,
            menu Machine;
        [Command::Shell(ShellCmd::SetPage(Page::Document(_)))] "shell.page", "Show Page", View,
            tagged("shell", "setPage");
        [Command::Shell(ShellCmd::OpenDocument(DocumentSubject::Model(_)))] "shell.document.open", "Open", View,
            tagged("shell", "openDocument");
        [Command::Shell(ShellCmd::CloseDocument(_))] "shell.document.close", "Close", File,
            tagged("shell", "closeDocument");
        [Command::Shell(ShellCmd::Design { .. })] "shell.design", "Select", View, tagged("shell", "design");
        [Command::Shell(ShellCmd::CloseDialog)] "shell.dialog.close", "Close Dialog", View, unit;
        [Command::Shell(ShellCmd::RuleSeverity { .. })] "shell.ruleSeverity", "Severity", View,
            tagged("shell", "ruleSeverity");
        [Command::Shell(ShellCmd::ResetRuleSeverities)] "shell.resetRuleSeverities", "Reset to Defaults", View,
            unit;
        [Command::Shell(ShellCmd::SetPanelWidth { .. })] "shell.panelWidth", "Panel Width", View,
            tagged("shell", "setPanelWidth");
        [Command::Shell(ShellCmd::SetTheme(_))] "shell.theme", "Theme", View, tagged("shell", "setTheme");
        [Command::Shell(ShellCmd::SystemTheme(_))] "shell.systemTheme", "System Appearance", View,
            tagged("shell", "systemTheme");
        [Command::Shell(ShellCmd::DismissNotice(_))] "shell.notice.dismiss", "Dismiss", View,
            tagged("shell", "dismissNotice");
        [Command::Shell(ShellCmd::Unsaved(_))] "shell.unsaved", "Unsaved Changes", File, tagged("shell", "unsaved");
        [Command::Shell(ShellCmd::ConfirmQuit)] "shell.confirmQuit", "Quit Anyway", File, unit;
        [Command::Shell(ShellCmd::Approve(_))] "shell.approve", "Approve", View, tagged("shell", "approve");
        [Command::Shell(ShellCmd::Deny(_))] "shell.deny", "Deny", View, tagged("shell", "deny");
        [Command::Shell(ShellCmd::SetDiagnostics(_))] "shell.diagnostics", "Diagnostics", View,
            tagged("shell", "setDiagnostics");

        // Machine
        [Command::Machine(MachineCmd::Discover)] "machine.discover", "Find Machines", Read, unit;
        [Command::Machine(MachineCmd::Connect(_))] "machine.connect", "Connect", Connect,
            tagged("machine", "connect");
        [Command::Machine(MachineCmd::Disconnect(_))] "machine.disconnect", "Disconnect", Connect,
            tagged("machine", "disconnect"), menu Machine;
        // Run lives on the Job page only: no menu item or shortcut runs a program.
        [Command::Machine(MachineCmd::Run)] "machine.run", "Run", Run, unit;
        [Command::Machine(MachineCmd::Stop)] "machine.stop", "Stop", Stop, unit, menu Machine, key command('.');
        [Command::Machine(MachineCmd::Command(MachineCommand::Jog { .. }))] "machine.jog", "Jog", Motion,
            machine("jog");
        [Command::Machine(MachineCmd::Command(MachineCommand::Home))] "machine.home", "Home Machine", Motion, unit,
            menu Machine;
        [Command::Machine(MachineCmd::Command(MachineCommand::Unlock))] "machine.unlock", "Unlock", Settings, unit,
            menu Machine;
        [Command::Machine(MachineCmd::Command(MachineCommand::Zero { .. }))] "machine.zero", "Zero", Motion,
            machine("zero");
        [Command::Machine(MachineCmd::Command(MachineCommand::TouchOff { .. }))] "machine.touchOff",
            "Touch Off", Motion, machine("touchOff");
        [Command::Machine(MachineCmd::Command(MachineCommand::GoTo { .. }))] "machine.goTo", "Go to", Motion,
            machine("goTo");
        [Command::Machine(MachineCmd::Command(MachineCommand::MoveTo { .. }))] "machine.moveTo", "Move to", Motion,
            machine("moveTo");
        [Command::Machine(MachineCmd::Command(MachineCommand::SpindleStart { .. }))] "machine.spindleStart",
            "Start Spindle", Spindle, machine("spindleStart");
        [Command::Machine(MachineCmd::Command(MachineCommand::SpindleStop))] "machine.spindleStop", "Stop Spindle",
            Spindle, unit, menu Machine;
        [Command::Machine(MachineCmd::Command(MachineCommand::Light { .. }))] "machine.light", "Work Light",
            Settings, machine("light");
        [Command::Machine(MachineCmd::Command(MachineCommand::FeedOverride { .. }))] "machine.feedOverride",
            "Feed Override", Motion, machine("feedOverride");
        [Command::Machine(MachineCmd::Command(MachineCommand::SpindleOverride { .. }))] "machine.spindleOverride",
            "Spindle Override", Spindle, machine("spindleOverride");
        [Command::Machine(MachineCmd::Command(MachineCommand::Pause))] "machine.pause", "Pause", Motion, unit,
            menu Machine;
        [Command::Machine(MachineCmd::Command(MachineCommand::Resume))] "machine.resume", "Resume", Motion, unit,
            menu Machine;
        [Command::Machine(MachineCmd::Command(MachineCommand::ConfirmToolChange))] "machine.confirmToolChange",
            "Tool Installed", Motion, unit;
        [Command::Machine(MachineCmd::Reset { .. })] "machine.reset", "Reset", Settings,
            tagged("machine", "reset", Command::Machine(MachineCmd::Reset { confirmed: false })), menu Machine;
        [Command::Machine(MachineCmd::ConsoleLine(_))] "machine.console", "Console", Motion,
            tagged("machine", "consoleLine");
        [Command::Machine(MachineCmd::Command(MachineCommand::SetWorkOffset { .. }))] "machine.setWorkOffset",
            "Set Work Offset", Motion, machine("setWorkOffset");
        [Command::Machine(MachineCmd::Command(MachineCommand::LightOffWhenIdle { .. }))] "machine.lightOffWhenIdle",
            "Automatic Work Light Off", Settings, machine("lightOffWhenIdle");
        [Command::Machine(MachineCmd::Command(MachineCommand::Beep { .. }))] "machine.beep", "Beep", Settings,
            machine("beep");
        [Command::Machine(MachineCmd::Command(MachineCommand::Vacuum { .. }))] "machine.vacuum", "Vacuum", Settings,
            machine("vacuum");
        [Command::Machine(MachineCmd::Command(MachineCommand::VacuumAuto { .. }))] "machine.vacuumAuto",
            "Vacuum Follows Spindle", Settings, machine("vacuumAuto");
        [Command::Machine(MachineCmd::Command(MachineCommand::ClearHeightMap))] "machine.clearHeightMap",
            "Clear Height Map", Settings, unit;
        [Command::Machine(MachineCmd::Command(MachineCommand::SetTool { .. }))] "machine.setTool", "Set Tool",
            Settings, machine("setTool");
        [Command::Machine(MachineCmd::Command(MachineCommand::ChangeTool { .. }))] "machine.changeTool",
            "Change Tool", Motion, machine("changeTool");
        [Command::Machine(MachineCmd::Command(MachineCommand::ProbeTouch { .. }))] "machine.probeTouch",
            "Probe Touch", Motion, machine("probeTouch");
        [Command::Machine(MachineCmd::DismissJob)] "machine.dismissJob", "Dismiss", Settings, unit;
        [Command::Machine(MachineCmd::ReadAnchors)] "machine.readAnchors", "Read Anchors", Read, unit;
        [Command::Machine(MachineCmd::WriteAnchors(_))] "machine.writeAnchors", "Write to Machine", Settings,
            tagged("machine", "writeAnchors");
        [Command::Machine(MachineCmd::ReadHeightMap)] "machine.readHeightMap", "Retrieve", Read, unit;
        [Command::Machine(MachineCmd::ReadSwitches)] "machine.readSwitches", "Read Switches", Read, unit;
        [Command::Machine(MachineCmd::ReadConfiguration)] "machine.readConfiguration", "Read Configuration", Read,
            unit;
        [Command::Machine(MachineCmd::WriteConfiguration(_))] "machine.writeConfiguration", "Save Configuration",
            Settings, tagged("machine", "writeConfiguration");

        // Playback
        [Command::Playback(PlaybackCmd::Play)] "playback.play", "Play", View, unit;
        [Command::Playback(PlaybackCmd::Pause)] "playback.pause", "Pause Preview", View, unit;
        [Command::Playback(PlaybackCmd::Toggle)] "playback.toggle", "Play or Pause", View, unit;
        [Command::Playback(PlaybackCmd::Seek(_))] "playback.seek", "Seek", View, tagged("playback", "seek");
        [Command::Playback(PlaybackCmd::SeekMove(_))] "playback.seekMove", "Go to Move", View,
            tagged("playback", "seekMove");
        [Command::Playback(PlaybackCmd::SeekLine(_))] "playback.seekLine", "Go to Line", View,
            tagged("playback", "seekLine");
        [Command::Playback(PlaybackCmd::Speed(_))] "playback.speed", "Playback Speed", View,
            tagged("playback", "speed");

        // Prepare
        [Command::Prepare(PrepareCmd::Select { .. })] "prepare.select", "Select", View, tagged("prepare", "select");
        [Command::Prepare(PrepareCmd::ClearSelection)] "prepare.clearSelection", "Clear Selection", View, unit;
        [Command::Prepare(PrepareCmd::SelectEntity(_))] "prepare.selectEntity", "Select", View,
            tagged("prepare", "selectEntity");
        [Command::Prepare(PrepareCmd::Search(_))] "prepare.search", "Search", View, tagged("prepare", "search");
        [Command::Prepare(PrepareCmd::ShowAll { .. })] "prepare.showAll", "Show All", View,
            tagged("prepare", "showAll");
        [Command::Prepare(PrepareCmd::Arrange(_))] "prepare.arrange", "Arrange", View, tagged("prepare", "arrange");
        [Command::Prepare(PrepareCmd::MoveAlong(_))] "prepare.moveAlong", "Move Along", View,
            tagged("prepare", "moveAlong");
        [Command::Prepare(PrepareCmd::SnapToPoints(_))] "prepare.snap", "Snap to Points", View,
            tagged("prepare", "snapToPoints");
        [Command::Prepare(PrepareCmd::DesignRules(_))] "prepare.designRules", "Check Design Rules", View,
            tagged("prepare", "designRules");
        [Command::Prepare(PrepareCmd::UseMachine { .. })] "prepare.machine", "Use Machine", Edit,
            tagged("prepare", "useMachine");
        [Command::Prepare(PrepareCmd::AddModel { .. })] "prepare.addModel", "Add Model", Edit,
            tagged("prepare", "addModel");
        [Command::Prepare(PrepareCmd::ReadSetupAnchors(_))] "prepare.readSetupAnchors", "Read Anchors", Read,
            tagged("prepare", "readSetupAnchors");
        [Command::Prepare(PrepareCmd::GoToCoordinate(_))] "prepare.goToCoordinate", "Go to", Motion,
            tagged("prepare", "goToCoordinate");
        [Command::Prepare(PrepareCmd::Pick(_))] "prepare.pick", "Pick in the 3D View", View,
            tagged("prepare", "pick");
        [Command::Prepare(PrepareCmd::PickAt { .. })] "prepare.pickAt", "Pick", Edit, tagged("prepare", "pickAt");
        [Command::Prepare(PrepareCmd::PickHover(_))] "prepare.pickHover", "Pick Hover", View,
            tagged("prepare", "pickHover");

        // Job
        [Command::Job(JobCmd::KeepTool(_))] "job.keepTool", "Keep T", View, tagged("job", "keepTool");
        [Command::Job(JobCmd::StartLine(_))] "job.startLine", "Start Line", View, tagged("job", "startLine");
        [Command::Job(JobCmd::ResumeFrom(_))] "job.resumeFrom", "Resume from Line", View, tagged("job", "resumeFrom");
        [Command::Job(JobCmd::DismissPrompt)] "job.dismissPrompt", "Dismiss", View, unit;
        [Command::Job(JobCmd::BackToLive)] "job.backToLive", "Back to Live", View, unit;
        [Command::Job(JobCmd::Follow(_))] "job.follow", "Follow", View, tagged("job", "follow");
        [Command::Job(JobCmd::ClearConsole)] "job.clearConsole", "Clear", View, unit;
        [Command::Job(JobCmd::SaveAnchorChoice(_))] "job.saveAnchorChoice", "Anchor", View,
            tagged("job", "saveAnchorChoice");
        [Command::Job(JobCmd::SaveAnchorFollow(_))] "job.saveAnchorFollow", "Move the Other Anchors with It", View,
            tagged("job", "saveAnchorFollow");

        // Device
        [Command::Device(DeviceCmd::CameraStart)] "device.cameraStart", "Start Camera", Read, unit;
        [Command::Device(DeviceCmd::CameraStop)] "device.cameraStop", "Stop Camera", Read, unit;
        [Command::Device(DeviceCmd::CameraFullscreen(_))] "device.cameraFullscreen", "Fullscreen", View,
            tagged("device", "cameraFullscreen");
        [Command::Device(DeviceCmd::JobCamera(_))] "device.jobCamera", "Job Camera", View,
            tagged("device", "jobCamera");
        [Command::Device(DeviceCmd::WorkLight(_))] "device.workLight", "Work Light Settings", View,
            tagged("device", "workLight");
        [Command::Device(DeviceCmd::Simulator(_))] "device.simulator", "Simulator", View,
            tagged("device", "simulator");
        [Command::Device(DeviceCmd::SimulatorSpeed(_))] "device.simulatorSpeed", "Simulator Speed", View,
            tagged("device", "simulatorSpeed");
        [Command::Device(DeviceCmd::JogStep(_))] "device.jogStep", "Jog Step", View, tagged("device", "jogStep");
        [Command::Device(DeviceCmd::JogSpeed(_))] "device.jogSpeed", "Jog Speed", View, tagged("device", "jogSpeed");
        [Command::Device(DeviceCmd::OriginAt(_))] "device.originAt", "Set Work Offset Here", View,
            tagged("device", "originSetup");
        [Command::Device(DeviceCmd::JogKeys(_))] "device.jogKeys", "Keyboard Jogging", View, tagged("device", "jogKeys");
        [Command::Device(DeviceCmd::DismissError)] "device.dismissError", "Dismiss", View, unit;
        // Profiles on this computer, never the machine.
        [Command::Device(DeviceCmd::Profiles(_))] "device.profiles", "Change Machine Profiles", Edit,
            tagged("device", "profiles");
        [Command::Device(DeviceCmd::UseProfile(_))] "device.profile", "Use Machine", Edit,
            tagged("device", "useProfile");
        [Command::Device(DeviceCmd::AnchorsEdit(_))] "device.anchorsEdit", "Edit Machine Positions", View,
            tagged("device", "anchorsEdit");
        [Command::Device(DeviceCmd::AnchorDraft { .. })] "device.anchorDraft", "Anchor Position", View,
            tagged("device", "anchorDraft");
        [Command::Device(DeviceCmd::ProbeAnchor)] "device.probeAnchor", "Probe Anchor", Edit, unit;

        // Import
        [Command::Import(ImportCmd::Drop(_))] "import.drop", "Drop Files", File, tagged("import", "drop");
        [Command::Import(ImportCmd::Answer(_))] "import.answer", "Answer", View, tagged("import", "answer");
        [Command::Import(ImportCmd::Apply)] "import.apply", "Import", Edit, unit;
        [Command::Import(ImportCmd::Cancel)] "import.cancel", "Cancel Import", View, unit;
        [Command::Import(ImportCmd::FusionPair { .. })] "import.fusionPair", "Pair with Autodesk Fusion", View,
            tagged("import", "fusionPair");
        [Command::Import(ImportCmd::FusionDismissPairing)] "import.fusionDismiss", "Cancel Pairing", View, unit;
        [Command::Import(ImportCmd::FusionRefresh)] "import.fusionRefresh", "Refresh Autodesk Fusion Documents", View,
            unit;
        [Command::Import(ImportCmd::FusionImportDocument(_))] "import.fusionImportDocument",
            "Import Document from Autodesk Fusion", File, tagged("import", "fusionImportDocument");
        [Command::Import(ImportCmd::FusionDisconnect)] "import.fusionDisconnect", "Disconnect Autodesk Fusion", View,
            unit;
        [Command::Import(ImportCmd::FusionUpdate { .. })] "import.fusionUpdate", "Update from Fusion", Edit,
            tagged("import", "fusionUpdate");
        [Command::Import(ImportCmd::FusionSendOffered(_))] "import.fusionSendOffered",
            "Take a Setup Sent from Autodesk Fusion", View, tagged("import", "fusionSendOffered");
        [Command::Import(ImportCmd::FusionSendConfirm(_))] "import.fusionSendConfirm",
            "Import the Setup Sent from Autodesk Fusion", File, tagged("import", "fusionSendConfirm");
        [Command::Import(ImportCmd::FusionSendDismiss(_))] "import.fusionSendDismiss",
            "Decline the Setup Sent from Autodesk Fusion", View, tagged("import", "fusionSendDismiss");
        // Materials library
        [Command::Material(MaterialCmd::Put(_))] "material.put", "Change Material", Edit, tagged("material", "put");
        [Command::Material(MaterialCmd::Remove(_))] "material.remove", "Remove Material", Edit,
            tagged("material", "remove");
        // Models library
        [Command::Model(ModelCmd::Add(_))] "model.add", "Add Model", File, tagged("model", "add");
        [Command::Model(ModelCmd::Remove(_))] "model.remove", "Remove Model", File, tagged("model", "remove");
        [Command::Model(ModelCmd::Tag { .. })] "model.tag", "Tag Model", Edit, tagged("model", "tag");
        [Command::Model(ModelCmd::Filter(_))] "model.filter", "Models of a Category", View,
            tagged("model", "filter");
        [Command::Model(ModelCmd::Copy(_))] "model.copy", "Copy to My Models", Edit, tagged("model", "copy");
        [Command::Model(ModelCmd::Edit { .. })] "model.edit", "Change Model", Edit, tagged("model", "edit");
        [Command::Model(ModelCmd::Mesh { .. })] "model.mesh", "Model Mesh…", File, tagged("model", "mesh");
        [Command::Import(ImportCmd::PartModel { .. })] "import.partModel", "Part Model…", File,
            tagged("import", "partModel");

        // PCB
        [Command::Pcb(PcbCmd::Files { .. })] "pcb.files", "PCB…", File, tagged("pcb", "files");
        [Command::Pcb(PcbCmd::Kicad { .. })] "pcb.kicad", "Import from KiCad…", File, tagged("pcb", "kicad");
        [Command::Pcb(PcbCmd::Convert)] "pcb.convert", "Generate", Edit, unit;
        [Command::Pcb(PcbCmd::Cancel)] "pcb.cancel", "Cancel", View, unit;
        [Command::Pcb(PcbCmd::SetExecutable(_))] "pcb.executable", "pcb2gcode", View, tagged("pcb", "setExecutable");
        [Command::Pcb(PcbCmd::CheckAgain)] "pcb.checkAgain", "Check Again", View, unit;
        [Command::Pcb(PcbCmd::ChooseExecutable)] "pcb.chooseExecutable", "Choose Executable", View, unit;
        [Command::Pcb(PcbCmd::Replace { .. })] "pcb.replace", "Replace File", File, tagged("pcb", "replace");
        [Command::Pcb(PcbCmd::UpdateLinked { .. })] "pcb.updateLinked", "Update", File, tagged("pcb", "updateLinked");
        [Command::Pcb(PcbCmd::ChooseTool { .. })] "pcb.chooseTool", "Select Tool…", View,
            tagged("pcb", "chooseTool");

        // Tool library
        [Command::Tools(ToolsCmd::Assign { .. })] "tools.assign", "Assign Tool", View, tagged("tools", "assign");
        [Command::Tools(ToolsCmd::Load)] "tools.load", "Load Tool", View, unit;
        [Command::Tools(ToolsCmd::Select(_))] "tools.select", "Edit Tool", View, tagged("tools", "select");
        [Command::Tools(ToolsCmd::Tab(_))] "tools.tab", "Tool Parameters", View, tagged("tools", "tab");
        [Command::Tools(ToolsCmd::Search(_))] "tools.search", "Search Tools", View, tagged("tools", "search");
        [Command::Tools(ToolsCmd::Kind(_))] "tools.kind", "Filter Tool Type", View, tagged("tools", "kind");
        [Command::Tools(ToolsCmd::Shank(_))] "tools.shank", "Filter Shank Diameter", View, tagged("tools", "shank");
        [Command::Tools(ToolsCmd::Catalog(_))] "tools.catalog", "Browse Tool Catalog", View,
            tagged("tools", "catalog");
        [Command::Tools(ToolsCmd::Sort { .. })] "tools.sort", "Sort Tools", View, tagged("tools", "sort");
        [Command::Tools(ToolsCmd::Draft(_))] "tools.draft", "Edit Tool Values", View, tagged("tools", "draft");
        [Command::Tools(ToolsCmd::New)] "tools.new", "New Tool", Edit, unit;
        [Command::Tools(ToolsCmd::Duplicate)] "tools.duplicate", "Duplicate Tool", Edit, unit;
        [Command::Tools(ToolsCmd::Delete)] "tools.delete", "Delete Tool", Edit, unit;
        [Command::Tools(ToolsCmd::UndoDelete)] "tools.undoDelete", "Undo Delete", Edit, unit;
        [Command::Tools(ToolsCmd::Save)] "tools.save", "Save Changes", Edit, unit;
        [Command::Tools(ToolsCmd::Use)] "tools.use", "Use Tool", Edit, unit;
        [Command::Tools(ToolsCmd::Close)] "tools.close", "Close Tool Library", View, unit;
        [Command::Tools(ToolsCmd::Pending(_))] "tools.pending", "Save changes to this tool?", Edit,
            tagged("tools", "pending");
        [Command::Tools(ToolsCmd::Import(_))] "tools.import", "Import Tool Library", File, tagged("tools", "import");
        [Command::Tools(ToolsCmd::Export(_))] "tools.export", "Export Tool Library", File, tagged("tools", "export");
        [Command::Tools(ToolsCmd::RetryCatalogs)] "tools.retryCatalogs", "Retry", View, unit;

        // Interactive flows (Prepare)
        [Command::Flow(FlowCmd::Start(_))] "flow.start", "Start Interactive", View, tagged("flow", "start");
        [Command::Flow(FlowCmd::Next)] "flow.next", "Next", View, unit;
        [Command::Flow(FlowCmd::Back)] "flow.back", "Back", View, unit;
        [Command::Flow(FlowCmd::Cancel)] "flow.cancel", "Cancel", View, unit;
        [Command::Flow(FlowCmd::Choose(_))] "flow.choose", "Choose", View, tagged("flow", "choose");
        [Command::Flow(FlowCmd::Value { .. })] "flow.value", "Change Value", View, tagged("flow", "value");
        [Command::Flow(FlowCmd::StoreAs(_))] "flow.storeAs", "Store as", View, tagged("flow", "storeAs");
        [Command::Flow(FlowCmd::SetWorkOffset(_))] "flow.setWorkOffset", "Override WCS", View,
            tagged("flow", "setWorkOffset");
        [Command::Flow(FlowCmd::GoToPicked { .. })] "flow.goToPicked", "Move to Picked Point", Motion,
            tagged("flow", "goToPicked");
        [Command::Flow(FlowCmd::DropPicked)] "flow.dropPicked", "Cancel", View, unit;
        [Command::Flow(FlowCmd::PickStart)] "flow.pickStart", "Pick Start Point", View, unit;
        [Command::Flow(FlowCmd::Run)] "flow.run", "Run", Run, unit;

        // Report
        [Command::Report(ReportCmd::Send(_))] "report.send", "Send", File, tagged("report", "send");
        [Command::Report(ReportCmd::OpenIssue(_))] "report.openIssue", "Open GitHub Issue", View,
            tagged("report", "openIssue");

        [Command::Shell(ShellCmd::OpenNotificationSettings)] "shell.openNotificationSettings", "Open Notification Settings", View, unit;

        // Help
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Glossary))] "shell.glossary", "G-code Glossary", View, unit,
            menu Help;
        [Command::Help(HelpCmd::ExportProtocolTrace(_))] "help.exportTrace", "Export Protocol Trace…", File,
            tagged("help", "exportProtocolTrace", Command::Help(HelpCmd::ExportProtocolTrace(None))),
            menu Help;
        [Command::Help(HelpCmd::ExportLog(_))] "help.exportLog", "Export Log…", File,
            tagged("help", "exportLog", Command::Help(HelpCmd::ExportLog(None))), menu Help;
        [Command::Shell(ShellCmd::OpenDialog(Dialog::Licenses))] "shell.licenses", "Open-Source Licenses…", View,
            unit, menu Help;
        [Command::Shell(ShellCmd::SetAllowAgents(_))] "shell.allowAgents", "Allow AI Agents", View,
            tagged("shell", "setAllowAgents");
        [Command::Shell(ShellCmd::InstallAgent(_))] "shell.installAgent", "Install in AI App", File,
            tagged("shell", "installAgent");
        [Command::Shell(ShellCmd::InstallFusionAddIn)] "shell.installFusionAddIn", "Install Add-In in Autodesk Fusion",
            File, unit;
        [Command::Help(HelpCmd::CheckForUpdates)] "help.checkForUpdates", "Check for Updates…", View, unit,
            menu Help;

        // Every other dialog, after the rows above that name one.
        [Command::Shell(ShellCmd::OpenDialog(_))] "shell.dialog.open", "Open Dialog", View,
            tagged("shell", "openDialog");
    }
    edits {
        SelectSetup "setup.select", "Select Setup", "selectSetup", Selection;
        RenameSetup "setup.rename", "Rename Setup", "renameSetup";
        RenameOperation "operation.rename", "Rename Operation", "renameOperation";
        SuppressOperation "operation.suppress", "Suppress Operation", "suppressOperation";
        SetupsAdd "setups.add", "Add Setup", "setupsAdd";
        SetupKeep "setup.keep", "Keep Setup", "setupKeep";
        SetupRemove "setup.remove", "Remove Setup", "setupRemove";
        SetupMove "setup.move", "Move Setup", "setupMove";
        SetupAssists "setup.assists", "Change Setup", "setupAssists";
        SetupStockRemove "setup.stock.remove", "Remove Stock", "setupStockRemove";
        ProjectModel "project.model", "Change Model", "projectModel";
        SetupPart "setup.partModel", "Change Part", "setupPart";
        SetupDismissNotice "setup.dismissNotice", "Dismiss", "setupDismissNotice";
        GroupsSet "groups.set", "Change Groups", "groupsSet";
        Occurrence "setup.occurrence", "Arrange Models", "occurrence";
        SetupMachine "setup.machine", "Use Machine", "setupMachine";
        ModelsPut "models.put", "Update Models", "modelsPut", Library;
        OperationAdd "operation.add", "Add Operation", "operationAdd";
        OperationRemove "operation.remove", "Remove Operation", "operationRemove";
        OperationDuplicate "operation.duplicate", "Duplicate", "operationDuplicate";
        OperationMoveToSetup "operation.moveToSetup", "Move to Setup", "operationMoveToSetup";
        OperationMove "operation.move", "Move Operation", "operationMove";
        OperationStopBefore "operation.stopBefore", "Pause Before", "operationStopBefore";
        OperationSuppressParts "operation.suppressParts", "Leave Out Paths", "operationSuppressParts";
        OperationSource "operation.source", "Change Program", "operationSource";
        OperationParam "operation.param", "Change Parameter", "operationParam";
        OperationTools "operation.tools", "Change Tools", "operationTools";
        ProbingAdd "probing.add", "Add Probing", "probingAdd";
        PcbAdd "pcb.add", "Add PCB Operations", "pcbAdd";
        PcbSet "pcb.set", "Change PCB Operation", "pcbSet";
        PcbGenerated "pcb.generated", "Update Toolpath", "pcbGenerated", Pcb2gcode;
        ToolAssign "tool.assign", "Assign Tool", "toolAssign";
        ToolRenumber "tool.renumber", "Renumber Tool", "toolRenumber";
        LibraryTools "library.tools", "Change Tool Library", "libraryTools";
        RuleSettingsSet "ruleSettings.set", "Change Design Rules", "ruleSettingsSet";
        HeightMapStore "heightMap.store", "Keep Height Map", "heightMapStore", Machine;
        ToolSetterFollow "toolSetter.follow", "Follow Tool Setter", "toolSetterFollow", Follow;
        AnchorsFollow "anchors.follow", "Follow Anchors", "anchorsFollow", Follow;
        SetupsMachine "setups.machine", "Use Machine", "setupsMachine";
        SavedPositionAdd "savedPosition.add", "Save Position", "savedPositionAdd";
        SavedPositionRename "savedPosition.rename", "Rename Saved Position", "savedPositionRename";
        SavedPositionRemove "savedPosition.remove", "Remove Saved Position", "savedPositionRemove";
        Command "workspace.command", "Import", "command", Import;
        Batch "edit.batch", "Change", "batch";
    }
}

impl Command {
    /// The command's stable dotted id: its row's.
    pub fn id(&self) -> &'static str {
        self.spec().id
    }

    /// What the command does: its row's effect.
    pub fn effect(&self) -> Effect {
        self.spec().effect
    }

    /// The command's label: its row's.
    pub fn label(&self) -> &'static str {
        self.spec().label
    }
}

/// Every command id with its row.
pub fn catalog() -> &'static [CommandSpec] {
    CATALOG
}

/// The row of `id`.
pub fn spec(id: &str) -> Option<&'static CommandSpec> {
    CATALOG.iter().find(|spec| spec.id == id)
}
