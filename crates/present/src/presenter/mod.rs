//! The presenter: the app's state as view models, each frame. What is costly to make (the scene,
//! the pick table, the G-code listing, the console lines) is kept and handed back as the same
//! `Arc` while its inputs are the same.
//!
//! This module composes the pages and holds the helpers every area shares; each area's view
//! models are built by the file of its name (`device_jog::vm`), owned with `vm/<area>.rs`.

mod agent_words;
mod agents;
mod anchors;
mod arrange;
mod camera;
mod configuration;
mod connect;
mod coordinates;
mod design;
mod design_inspector;
mod design_rules;
mod device_accessories;
mod device_card;
mod device_coordinates;
mod device_header;
mod device_jog;
mod device_overrides;
mod device_spindle;
mod device_status;
mod device_tool;
mod diagnosis;
mod diagnostics;
mod dialogs;
mod flow;
mod flow_words;
mod fusion;
mod fusion_words;
mod glossary;
mod height_grid;
mod height_map;
mod home;
mod import;
mod import_words;
mod inspection;
mod inspector_coordinate;
mod inspector_operation;
mod inspector_setup;
mod inspector_tools;
mod install;
mod job_checklist;
mod job_console;
mod job_details;
mod job_listing;
mod job_overlays;
mod job_prompts;
mod job_stages;
pub(crate) mod job_timeline;
mod job_toolbar;
mod library_words;
mod machine_words;
mod materials;
mod model_card;
mod model_panel;
mod model_tree;
mod models;
mod notices;
pub(crate) mod param_words;
mod pcb;
mod pcb_words;
mod picking;
mod point_panel;
mod prepare_toolbar;
mod prepare_tree;
mod profiles;
mod progress_words;
mod project_words;
pub(crate) mod reason_words;
mod relation;
mod report_words;
mod selection;
mod settings;
mod shell;
mod simulator;
mod strategy_picture;
mod tool_library;
mod tool_list;
mod viewport;
mod visibility;

use std::sync::Arc;

use openspindle_app::{
    AppState, Command, Document, DocumentSubject, MachineCmd, Page, ShellCmd, ViewportId, Work, availability,
};
use openspindle_mesh::MeshData;
use openspindle_ports::{
    ItemRef, JobPhase, JobState, MachineCommand, MachineSnapshot, MachineState, ModelRef, SetupId,
    ToolpathData, WaitReason,
};

use openspindle_app::job::progress::program_line;

use crate::format::count;
use crate::icon::IconId;
use crate::scene_build::{SceneInput, SceneMemo, SceneSources, ShownToolpath, Visibilities, build_scene};
use crate::vm::*;

/// Turns the app's state into an [`AppView`] each frame, keeping what is costly to rebuild.
#[derive(Default)]
pub struct Presenter {
    scene: SceneMemo,
    picks: viewport::PicksMemo,
    listing: job_listing::ListingMemo,
    timeline: job_timeline::TimelineMemo,
    console: job_console::ConsoleMemo,
    diagnostics: diagnostics::DiagnosticsMemo,
    height_map: height_map::GridMemo,
    tree: prepare_tree::TreeMemo,
    design: design::DesignMemo,
    nc_source: inspector_operation::SourceMemo,
    tool_list: tool_list::ListMemo,
    /// The shown approval's title and details, made once per request.
    approval: Option<(openspindle_app::ApprovalId, crate::approval::Description)>,
}

impl std::fmt::Debug for Presenter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Presenter").field("scene", &self.scene).finish_non_exhaustive()
    }
}

/// The app's state as the scene builder reads it.
struct StateSources<'a>(&'a AppState);

impl SceneSources for StateSources<'_> {
    /// With the project in front to prepare, a flow's setup shows the flow's preview in place of
    /// its program, nothing while there is none.
    fn toolpath(&self, plate: &SetupId) -> Option<&Arc<ToolpathData>> {
        let state = self.0;
        let flow = state.prepare.flow.as_ref().filter(|_| state.shell.preparing());
        if let Some(flow) = flow
            && flow.subject.setup() == plate
        {
            return flow.preview.data.as_ref();
        }
        state.toolpaths.get(plate).and_then(|slot| slot.ready())
    }

    fn mesh(&self, key: &ModelRef) -> Option<&Arc<MeshData>> {
        self.0.mesh(key)
    }

    /// The Job page draws the program the machine plays: an operation's eye is Prepare's.
    fn hidden(&self, item: &ItemRef) -> bool {
        let played = matches!(item, ItemRef::Operation { .. }) && matches!(self.0.shell.page, Page::Job);
        !played && self.0.view.is_hidden(item)
    }

    fn hides_nothing(&self) -> bool {
        self.0.view.hidden.is_empty()
    }

    fn visibility(&self) -> Visibilities {
        Visibilities::of(&self.0.view.visibility)
    }

    fn materials(&self) -> Option<&Arc<openspindle_ports::composition::MaterialLibrary>> {
        self.0.libraries.materials.as_ref()
    }
}

/// The one toolpath the view shows: an interactive flow's preview while one runs; on the Job
/// page the selected setup's program; in Prepare the operation (or section's operation) last
/// selected, unless it is hidden; else none.
fn shown_toolpath(state: &AppState) -> ShownToolpath {
    if let Some(flow) = &state.prepare.flow {
        return ShownToolpath::Setup(flow.subject.setup().clone());
    }
    if matches!(state.shell.page, Page::Job) {
        return state.workspace.outline.selected.clone().map_or(ShownToolpath::None, ShownToolpath::Setup);
    }
    state
        .prepare
        .selection
        .iter()
        .rev()
        .find_map(|item| match item {
            ItemRef::Operation { setup: plate, operation }
            | ItemRef::Section { setup: plate, operation, .. } => {
                let shown = !state
                    .view
                    .is_hidden(&ItemRef::Operation { setup: plate.clone(), operation: operation.clone() });
                shown.then(|| ShownToolpath::Operation(plate.clone(), operation.clone()))
            }
            _ => None,
        })
        .unwrap_or(ShownToolpath::None)
}

impl Presenter {
    /// The view models for `state`, at `Instant::now()`: a convenience only. The root calls
    /// [`Presenter::view_at`] with the time from the app's `Clock`, the one `Core` reads, so
    /// approval ages and expiry agree with the app's.
    pub fn view(&mut self, state: &AppState) -> AppView {
        self.view_at(state, std::time::Instant::now())
    }

    /// The view models for `state` at `now` (the clock the app's `Core` reads).
    pub fn view_at(&mut self, state: &AppState, now: std::time::Instant) -> AppView {
        let outline = &state.workspace.outline;
        let selected = outline.selected.as_ref();
        let sources = StateSources(state);
        let input = SceneInput {
            outline,
            sources: &sources,
            active: selected,
            selected,
            selection: &state.prepare.selection,
            picking: picking::scene_input(state),
            standing_tools: state.shell.preparing() && state.prepare.flow.is_none(),
            flow_tool: state
                .prepare
                .flow
                .as_ref()
                .and_then(|flow| flow.spec.tool.as_ref())
                .map(|tool| (tool.number, tool.id.as_str())),
            coordinates: coordinates::scene_marks(state),
            trim_travel: state.shell.preparing(),
            toolpath: shown_toolpath(state),
        };
        let scene = build_scene(&input, &mut self.scene);

        let page = match state.shell.page {
            Page::Home => PageVm::Home(home::vm(state)),
            Page::Document(id) => match state.shell.document(id) {
                Some(document @ Document { subject: DocumentSubject::Model(model), .. }) => {
                    match state.model_library.list.iter().flatten().find(|listed| listed.id == *model) {
                        Some(model) => PageVm::Design(design::vm(state, document, model, &mut self.design)),
                        // Its tab closes with it.
                        None => PageVm::Home(home::vm(state)),
                    }
                }
                _ => PageVm::Prepare(PrepareVm {
                    sidebar: sidebar(state, &mut self.tree),
                    viewport: viewport::vm(
                        state,
                        ViewportId::Document(id),
                        &scene,
                        None,
                        &self.scene,
                        &mut self.picks,
                    ),
                    toolbar: prepare_toolbar::vm(state),
                    arrange: arrange::vm(state, &scene, &self.scene),
                    flow: flow::vm(state),
                }),
            },
            Page::Job => {
                let playback = viewport::job_playback(state, &self.scene);
                let diagnostics = self.diagnostics.get(state);
                PageVm::Job(JobVm {
                    details: job_details::vm(state, Arc::clone(&diagnostics.list)),
                    viewport: viewport::vm(
                        state,
                        ViewportId::Job,
                        &scene,
                        playback,
                        &self.scene,
                        &mut self.picks,
                    ),
                    overlays: job_overlays::vm(state),
                    camera: camera::job(state, &scene, &self.scene),
                    timeline: self.timeline.vm(state),
                    program: ProgramVm {
                        listing: self.listing.vm(state, diagnostics.lines),
                        console: self.console.get(state),
                    },
                })
            }
            Page::Device => PageVm::Device(device(state, &scene, &self.scene)),
        };
        // A project being opened replaces Home and the project's page: they wait for it.
        let page = match (state.work.get(&Work::OpenProject), &page) {
            (Some(underway), PageVm::Home(_) | PageVm::Prepare(_)) => {
                PageVm::Loading(LoadingVm::new(reason_words::reason_text(&underway.doing)))
            }
            _ => page,
        };

        let (approvals, repaint_after) = crate::approval::approvals(state, now, &mut self.approval);
        AppView {
            shell: shell::vm(state, approvals),
            repaint_after,
            page,
            dialog: state
                .shell
                .dialog
                .as_ref()
                .map(|dialog| {
                    dialogs::vm(state, dialog, &mut self.height_map, &mut self.nc_source, &mut self.tool_list)
                })
                .or_else(|| job_prompts::dialog(state).map(DialogVm::ToolChange)),
            notices: state.notices.iter().map(|notice| notices::vm(state, notice)).collect(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pages

fn sidebar(state: &AppState, tree: &mut prepare_tree::TreeMemo) -> SidebarVm {
    SidebarVm {
        tree: prepare_tree::with_coordinates(&tree.get(state), setup_coordinates(state)),
        inspector: inspector_setup::vm(state),
    }
}

/// Each setup's Coordinates, in the setups' order, as the tree's search finds them: all of a setup
/// that matches by its own words.
fn setup_coordinates(state: &AppState) -> Vec<(SetupId, crate::vm::TreeNodeVm)> {
    let query = state.prepare.search.trim().to_lowercase();
    let plates = &state.workspace.outline.setups;
    plates
        .iter()
        .enumerate()
        .map(|(index, plate)| {
            let all = model_tree::hits(&query, &format!("Setup {} {}", index + 1, plate.name));
            (plate.id.clone(), coordinates::vm(state, plate, &query, all))
        })
        .collect()
}

fn device(state: &AppState, scene: &Arc<openspindle_scene::Scene>, memo: &SceneMemo) -> DeviceVm {
    DeviceVm {
        header: device_header::vm(state),
        status: device_status::vm(state),
        coordinates: device_coordinates::vm(state),
        jog: device_jog::vm(state),
        spindle: device_spindle::vm(state),
        overrides: device_overrides::vm(state),
        accessories: device_accessories::vm(state),
        tool: device_tool::vm(state),
        camera: camera::device(state, scene, memo),
        diagnosis: diagnosis::vm(state),
        anchors: anchors::vm(state),
        height_map: height_map::vm(state),
        configuration: configuration::vm(state),
        simulator: simulator::vm(state),
    }
}

// ---------------------------------------------------------------------------------------------
// Shared helpers

/// A control emitting `command`, as available as the app says.
fn action(state: &AppState, label: impl Into<String>, command: Command) -> ActionVm {
    let availability = availability(state, &command);
    ActionVm::new(label, command, availability.into())
}

/// Stop, as the header, the Job toolbar and the Device page all show it: available exactly as
/// the snapshot's Stop entry says, with nothing added here.
fn stop_action(state: &AppState) -> ActionVm {
    action(state, "Stop", Command::Machine(MachineCmd::Stop))
}

fn machine(command: MachineCommand) -> Command {
    Command::Machine(MachineCmd::Command(command))
}

fn shell(command: ShellCmd) -> Command {
    Command::Shell(command)
}

/// A device card's header: its title, a single compact row.
fn card_header(title: &str) -> crate::vm::HeaderVm {
    crate::vm::HeaderVm::new(title)
}

fn close(state: &AppState) -> ActionVm {
    action(state, crate::vm::CLOSE, shell(ShellCmd::CloseDialog))
}

fn cancel(state: &AppState) -> ActionVm {
    action(state, "Cancel", shell(ShellCmd::CloseDialog))
}

fn reading(label: &'static str, value: String, unit: &'static str) -> ReadingVm {
    ReadingVm::new(label, value, unit)
}

/// The line the job's player reports: the job's progress, else the telemetry's.
fn job_line(snapshot: &MachineSnapshot, job: &JobState) -> Option<u32> {
    job.progress.map(|progress| program_line(progress.line)).or_else(|| {
        snapshot.telemetry.as_ref().and_then(|t| t.job).map(|progress| program_line(progress.line))
    })
}

/// A job's badge, as `jobStatus` words it.
fn job_status(job: &JobState) -> JobStatusVm {
    let percent = job.progress.map(|progress| progress.percent);
    let with_percent = |label: &str, percent: Option<f64>| match percent {
        Some(p) if p.is_finite() => format!("{label} · {}%", p.max(0.0).floor()),
        _ => label.to_owned(),
    };
    let transfer = |done: u64| match job.transfer.total_bytes {
        0 => None,
        total => Some(done as f64 / total as f64 * 100.0),
    };
    let (label, tone, busy) = match job.phase {
        JobPhase::Preparing => (with_percent("Preparing", percent), Tone::Secondary, true),
        JobPhase::Starting if job.progress.is_none() => {
            (with_percent("Starting", None), Tone::Secondary, true)
        }
        JobPhase::Uploading => {
            (with_percent("Uploading", transfer(job.transfer.uploaded_bytes)), Tone::Secondary, true)
        }
        JobPhase::Verifying => {
            (with_percent("Verifying", transfer(job.transfer.verified_bytes)), Tone::Secondary, true)
        }
        JobPhase::Starting | JobPhase::Running => (with_percent("Running", percent), Tone::Secondary, true),
        JobPhase::Paused => (paused_label(job), Tone::Default, false),
        JobPhase::Finishing => ("Finishing".to_owned(), Tone::Secondary, true),
        JobPhase::Cleaning => ("Bed Cleaning".to_owned(), Tone::Secondary, true),
        JobPhase::Reconnecting => ("Reconnecting".to_owned(), Tone::Secondary, true),
        JobPhase::Completed => ("Completed".to_owned(), Tone::Secondary, false),
        JobPhase::Stopped => ("Stopped".to_owned(), Tone::Outline, false),
        JobPhase::Failed => ("Failed".to_owned(), Tone::Destructive, false),
        JobPhase::Unverified => ("Unverified".to_owned(), Tone::Destructive, false),
        JobPhase::Lost => ("Connection Lost".to_owned(), Tone::Destructive, false),
    };
    let icon = match job.phase {
        _ if busy => None,
        JobPhase::Paused => match job.wait.as_ref().map(|wait| wait.reason) {
            Some(WaitReason::ToolChange) => Some(IconId::Wrench),
            _ => Some(IconId::CirclePause),
        },
        JobPhase::Completed => Some(IconId::CircleCheck),
        JobPhase::Stopped => Some(IconId::Square),
        _ => Some(IconId::TriangleAlert),
    };
    JobStatusVm { label, tone, busy, icon }
}

fn paused_label(job: &JobState) -> String {
    match job.wait.as_ref().map(|wait| wait.reason) {
        Some(WaitReason::ToolChange) => job_prompts::TOOL_CHANGE.to_owned(),
        Some(WaitReason::ProgramPause) => "Program Pause".to_owned(),
        Some(WaitReason::Hold) | None => "Paused".to_owned(),
    }
}

/// The firmware's state, named for the person at the machine.
fn state_label(state: MachineState) -> &'static str {
    match state {
        MachineState::Idle => "Idle",
        MachineState::Run => "Running",
        MachineState::Home => "Homing",
        MachineState::Hold => "Hold",
        MachineState::Pause => "Paused",
        MachineState::Wait => "Waiting",
        MachineState::Tool => job_prompts::TOOL_CHANGE,
        MachineState::Alarm => "Alarm",
        MachineState::Sleep => "Sleep",
    }
}
