//! Preferences: read once at start, written a moment after each change. Also the diagnostics
//! settings (Settings › Privacy), and the device the app connected to last, which a launch
//! connects to again once (connecting never moves the machine).

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use std::path::Path;

use openspindle_ports::host::{Diagnostics, DiagnosticsPatch};
use openspindle_ports::{
    ConnectTarget, ConnectionStatus, HostError, ImportedDocument, ViewerProjection, ViewerStyle,
};
use openspindle_scene::{Projection, VisualStyle};

/// A preference a command changes.
#[derive(Clone, Copy)]
pub(super) enum PrefField {
    Theme,
    Panel(PanelId),
    ShowRapids,
    AllowAgents,
    VisualStyle,
    Projection,
    RecentProjects,
    ImportedDocuments,
    RecentTools,
}

/// Which preferences were changed before the stored ones were read.
#[derive(Clone, Copy, Default)]
pub(super) struct PrefsTouched {
    theme: bool,
    prepare_sidebar: bool,
    job_details: bool,
    job_program: bool,
    show_rapids: bool,
    allow_agents: bool,
    visual_style: bool,
    projection: bool,
    recent_projects: bool,
    imported_documents: bool,
    recent_tools: bool,
}

impl PrefsTouched {
    pub(super) fn mark(&mut self, field: PrefField) {
        match field {
            PrefField::Theme => self.theme = true,
            PrefField::Panel(PanelId::PrepareSidebar) => self.prepare_sidebar = true,
            PrefField::Panel(PanelId::JobDetails) => self.job_details = true,
            PrefField::Panel(PanelId::JobProgram) => self.job_program = true,
            PrefField::ShowRapids => self.show_rapids = true,
            PrefField::AllowAgents => self.allow_agents = true,
            PrefField::VisualStyle => self.visual_style = true,
            PrefField::Projection => self.projection = true,
            PrefField::RecentProjects => self.recent_projects = true,
            PrefField::ImportedDocuments => self.imported_documents = true,
            PrefField::RecentTools => self.recent_tools = true,
        }
    }

    /// `stored`, with the fields touched taken from `current`.
    pub(super) fn merge(self, stored: UiPrefs, current: UiPrefs) -> UiPrefs {
        let mut merged = stored;
        if self.theme {
            merged.theme = current.theme;
        }
        if self.prepare_sidebar {
            merged.panel_widths.prepare_sidebar = current.panel_widths.prepare_sidebar;
        }
        if self.job_details {
            merged.panel_widths.job_details = current.panel_widths.job_details;
        }
        if self.job_program {
            merged.panel_widths.job_program = current.panel_widths.job_program;
        }
        if self.show_rapids {
            merged.show_rapids = current.show_rapids;
        }
        if self.allow_agents {
            merged.allow_agents = current.allow_agents;
        }
        if self.visual_style {
            merged.visual_style = current.visual_style;
        }
        if self.projection {
            merged.projection = current.projection;
        }
        if self.recent_projects {
            // The projects opened before the stored list was read come first.
            let mut recent = current.recent_projects;
            recent.extend(merged.recent_projects);
            merged.recent_projects = recent_list(recent, RECENT_PROJECTS);
        }
        if self.imported_documents {
            let mut imported = current.imported_documents;
            imported.extend(merged.imported_documents);
            merged.imported_documents = imported_list(imported);
        }
        if self.recent_tools {
            let mut recent = current.recent_tools;
            recent.extend(merged.recent_tools);
            merged.recent_tools = recent_list(recent, RECENT_TOOLS);
        }
        merged
    }
}

impl Core {
    /// The log level and automatic reports. The change shows at once; one the host could not
    /// keep is undone, and says why.
    pub(super) fn set_diagnostics(&mut self, patch: DiagnosticsPatch) {
        let previous = self.state.prefs.diagnostics;
        let shown = &mut self.state.prefs.diagnostics;
        shown.log_level = patch.log_level.unwrap_or(shown.log_level);
        shown.report_automatically = patch.report_automatically.unwrap_or(shown.report_automatically);
        self.state.prefs.diagnostics_error = None;
        let diagnostics = self.services.diagnostics.clone();
        let inbox = self.inbox.clone();
        let task = self.spawn(async move {
            let result = diagnostics.update(patch).await;
            inbox.post(Event::Done(Box::new(move |core| core.diagnostics_changed(previous, result)))).await;
        });
        self.io_tasks.push(task);
    }

    fn diagnostics_changed(&mut self, previous: Diagnostics, result: Result<Diagnostics, HostError>) {
        match result {
            Ok(settings) => self.state.prefs.diagnostics = settings,
            Err(error) => {
                log::warn!("The diagnostics settings were not saved: {error}");
                self.state.prefs.diagnostics = previous;
                self.state.prefs.diagnostics_error =
                    Some(ProjectReason::SettingUnsaved { error: error.to_string() }.into());
            }
        }
    }

    /// At launch: one attempt to connect to the device the app connected to last. It connects
    /// only while nothing is connected or connecting, as the user's own Connect would, and is
    /// never retried; a device that is off fails within the handshake timeout.
    pub(super) fn reconnect_last_device(&mut self) {
        if self.state.prefs.reconnect_started {
            return;
        }
        self.state.prefs.reconnect_started = true;
        let last = self.services.last_device.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let Some(device) = last.read().await else { return };
            inbox.post(Event::Done(Box::new(move |core| core.reconnect(device)))).await;
        });
    }

    fn reconnect(&mut self, device: ConnectTarget) {
        if self.state.prefs.last_device.is_none() {
            self.state.prefs.last_device = Some(device.clone());
        }
        let idle = self.state.machine.snapshot.connection.status == ConnectionStatus::Disconnected
            && self.state.machine.in_flight.is_none();
        if !idle {
            return;
        }
        log::info!("Connecting to the last machine, {}:{}", device.host, device.port);
        let request =
            ConnectRequest { host: device.host, port: device.port, name: device.name, confirmed: None };
        let _ = self.execute(Command::Machine(MachineCmd::Connect(request)), Origin::User);
    }

    /// Records the device connected to, for the next launch; written only when it is another.
    pub(super) fn remember_device(&mut self) {
        let connection = &self.state.machine.snapshot.connection;
        if connection.status != ConnectionStatus::Connected {
            return;
        }
        let Some(device) = &connection.device else { return };
        let target =
            ConnectTarget { host: device.host.clone(), port: device.port, name: Some(device.name.clone()) };
        if self.state.prefs.last_device.as_ref() == Some(&target) {
            return;
        }
        self.state.prefs.last_device = Some(target.clone());
        let last = self.services.last_device.clone();
        let task = self.spawn(async move {
            if let Err(error) = last.remember(target).await {
                log::error!("The last used machine was not recorded: {error}");
            }
        });
        self.io_tasks.push(task);
    }

    /// Notes `path` as the latest project opened or saved, for Home's Recent projects.
    pub(super) fn remember_project(&mut self, path: &Path) {
        let recent = &mut self.state.prefs.prefs.recent_projects;
        if recent.first().map(PathBuf::as_path) == Some(path) {
            return;
        }
        let mut list = vec![path.to_path_buf()];
        list.append(recent);
        *recent = recent_list(list, RECENT_PROJECTS);
        self.prefs_changed(PrefField::RecentProjects);
    }

    /// Notes the Autodesk Fusion documents `documents` (id and name) as imported from now, for
    /// Home's Autodesk Fusion Documents.
    pub(super) fn remember_documents(&mut self, documents: Vec<(String, String)>) {
        if documents.is_empty() {
            return;
        }
        let at = unix_ms();
        let mut list: Vec<ImportedDocument> =
            documents.into_iter().map(|(id, name)| ImportedDocument { id, name, imported_at: at }).collect();
        list.append(&mut self.state.prefs.prefs.imported_documents);
        self.state.prefs.prefs.imported_documents = imported_list(list);
        self.prefs_changed(PrefField::ImportedDocuments);
    }

    /// Notes the library tool `id` as the latest chosen, for the tool library's Recent.
    pub(super) fn remember_tool(&mut self, id: &str) {
        let recent = &mut self.state.prefs.prefs.recent_tools;
        if recent.first().map(String::as_str) == Some(id) {
            return;
        }
        let mut list = vec![id.to_owned()];
        list.append(recent);
        *recent = recent_list(list, RECENT_TOOLS);
        self.prefs_changed(PrefField::RecentTools);
    }

    pub(super) fn load_prefs(&mut self) {
        self.state.prefs.diagnostics = self.services.diagnostics.get();
        self.state.prefs.reporting = self.services.diagnostics.reporting();
        let prefs = self.services.prefs.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = prefs.load().await;
            inbox.post(Event::PrefsLoaded(result)).await;
        });
    }

    /// Writes the preferences a moment after the last change. Before the stored ones are read,
    /// it notes which the user changed, so the load keeps them.
    pub(super) fn prefs_changed(&mut self, field: PrefField) {
        if !self.state.prefs_loaded {
            self.prefs.touched.mark(field);
            return;
        }
        self.schedule_prefs_save();
    }

    pub(super) fn schedule_prefs_save(&mut self) {
        let (prefs, cx) = cx!(self, prefs);
        prefs.schedule(&cx);
    }

    pub(super) fn save_prefs(&mut self) {
        let (prefs, mut cx) = cx!(self, prefs);
        prefs.save(&mut cx);
    }
}

impl Prefs {
    /// Writes the preferences a moment from now, waking the UI then.
    fn schedule(&mut self, cx: &Cx) {
        self.due = Some(cx.clock.now() + PREFS_DEBOUNCE);
        let waker = cx.waker.clone();
        cx.spawn(async move {
            tokio::time::sleep(PREFS_DEBOUNCE).await;
            waker();
        });
    }

    /// Writes the preferences now, when they differ from the stored ones.
    fn save(&mut self, cx: &mut Cx) {
        self.due = None;
        let current = current_prefs(cx.state);
        if current == self.saved {
            return;
        }
        self.saved = current.clone();
        let prefs = cx.services.prefs.clone();
        let inbox = cx.inbox.clone();
        let task = cx.spawn(async move {
            if let Err(error) = prefs.save(current).await {
                inbox.post(Event::PrefsSaved(Err(error))).await;
            }
        });
        cx.io_tasks.push(task);
    }
}

impl Area for Prefs {
    /// Writes the preferences once their moment came. The state does not change.
    fn follow(&mut self, cx: &mut Cx) -> bool {
        if self.due.is_some_and(|due| cx.clock.now() >= due) {
            self.save(cx);
        }
        false
    }
}

/// The preferences as the state has them now.
pub(super) fn current_prefs(state: &AppState) -> UiPrefs {
    UiPrefs {
        theme: state.shell.theme,
        panel_widths: state.shell.panel_widths,
        show_rapids: state.view.show_rapids,
        visual_style: style_pref(state.view.style),
        projection: projection_pref(state.view.projection),
        ..state.prefs.prefs.clone()
    }
}

/// How many recent projects the preferences keep.
const RECENT_PROJECTS: usize = 8;
/// How many imported documents the preferences keep: as many as recent projects.
const IMPORTED_DOCUMENTS: usize = RECENT_PROJECTS;
/// How many recently chosen tools the preferences keep.
const RECENT_TOOLS: usize = 12;

/// `items` as the preferences keep them: each once, where it first stands, at most `most`.
fn recent_list<T: PartialEq>(items: Vec<T>, most: usize) -> Vec<T> {
    let mut list: Vec<T> = Vec::with_capacity(most);
    for item in items {
        if list.len() == most {
            break;
        }
        if !list.contains(&item) {
            list.push(item);
        }
    }
    list
}

/// `items` as the preferences keep them: each document once, where it first stands, at most
/// `IMPORTED_DOCUMENTS`.
fn imported_list(items: Vec<ImportedDocument>) -> Vec<ImportedDocument> {
    let mut list: Vec<ImportedDocument> = Vec::with_capacity(IMPORTED_DOCUMENTS);
    for item in items {
        if list.len() == IMPORTED_DOCUMENTS {
            break;
        }
        if !list.iter().any(|kept| kept.id == item.id) {
            list.push(item);
        }
    }
    list
}

/// The visual style as the preferences keep it.
fn style_pref(style: VisualStyle) -> ViewerStyle {
    match style {
        VisualStyle::Smooth => ViewerStyle::Smooth,
        VisualStyle::Edges => ViewerStyle::Edges,
    }
}

/// The visual style the preferences keep.
pub(super) fn style_from(pref: ViewerStyle) -> VisualStyle {
    match pref {
        ViewerStyle::Smooth => VisualStyle::Smooth,
        ViewerStyle::Edges => VisualStyle::Edges,
    }
}

/// The projection as the preferences keep it.
fn projection_pref(projection: Projection) -> ViewerProjection {
    match projection {
        Projection::Orthographic => ViewerProjection::Orthographic,
        Projection::Perspective => ViewerProjection::Perspective,
        Projection::PerspectiveOrthoFaces => ViewerProjection::PerspectiveOrthoFaces,
    }
}

/// The projection the preferences keep.
pub(super) fn projection_from(pref: ViewerProjection) -> Projection {
    match pref {
        ViewerProjection::Orthographic => Projection::Orthographic,
        ViewerProjection::Perspective => Projection::Perspective,
        ViewerProjection::PerspectiveOrthoFaces => Projection::PerspectiveOrthoFaces,
    }
}
