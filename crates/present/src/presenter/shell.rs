//! The header and what the whole window shares: the tabs, the job indicator, the menus from the
//! catalog, Stop and the help card; the catalog's keyboard shortcuts and what files dropped on
//! the window may be.

use openspindle_app::{
    AppState, Command, Document, DocumentSubject, MachineCmd, NC_PROGRAMS, Page, PanelId, ShellCmd, Work,
    catalog,
};

use super::{action, job_status, shell, stop_action};
use crate::IconId;
use crate::vm::{
    ApprovalsVm, DropVm, EmptyVm, JobIndicatorVm, LoadingVm, MenuEntryVm, MenuVm, ShellVm, ShortcutVm, TabVm,
};

pub(super) fn vm(state: &AppState, approvals: ApprovalsVm) -> ShellVm {
    let snapshot = &state.machine.snapshot;
    let page = state.shell.page;
    let agents_button = super::agents::agents_button(state);
    let running = snapshot.job_active();
    let tab = |tab: Page, label: &str| TabVm {
        page: tab,
        active: tab == page,
        running: tab == Page::Job && running,
        busy: None,
        action: action(state, label, shell(ShellCmd::SetPage(tab))),
        close: None,
    };
    let mut tabs = vec![tab(Page::Home, "Home")];
    tabs.extend(state.shell.documents.iter().map(|document| document_tab(state, document)));
    tabs.push(tab(Page::Job, "Job"));
    tabs.push(tab(Page::Device, "Machine"));
    let job = match (&snapshot.job, page) {
        (Some(job), current) if current != Page::Job => Some(JobIndicatorVm {
            status: job_status(job),
            title: "Open the Job Tab",
            action: action(state, "Open the Job Tab", shell(ShellCmd::SetPage(Page::Job))),
        }),
        _ => None,
    };
    let title = project_name(state);
    ShellVm {
        title,
        dirty: state.unsaved(),
        attention: state.shell.attention,
        close_approved: state.shell.close_approved,
        tabs,
        job,
        theme: state.shell.theme,
        panel_widths: state.shell.panel_widths,
        menus: menus(state),
        stop: stop_action(state),
        agents: agents_button,
        approvals,
        drop: drop_target(state),
    }
}

/// The project's name: its file's, else the name it carries.
pub(super) fn project_name(state: &AppState) -> String {
    let file = state.workspace.file.as_ref().and_then(|file| file.file_stem());
    match file {
        Some(stem) => stem.to_string_lossy().into_owned(),
        None => state.workspace.outline.name.clone(),
    }
}

/// An open document's tab, named after its subject, with its close button.
fn document_tab(state: &AppState, document: &Document) -> TabVm {
    let page = Page::Document(document.id);
    let project = project_name(state);
    let model = |id: &String| state.model_library.list.iter().flatten().find(|model| model.id == *id);
    let name = match &document.subject {
        DocumentSubject::Project => project.as_str(),
        DocumentSubject::Model(id) => model(id).map_or("Model", |model| model.name.as_str()),
    };
    TabVm {
        page,
        active: state.shell.page == page,
        running: false,
        busy: match &document.subject {
            DocumentSubject::Project => state
                .work
                .get(&Work::SaveProject)
                .map(|underway| LoadingVm::new(super::reason_words::reason_text(&underway.doing))),
            DocumentSubject::Model(id) => match model(id) {
                Some(_) => None,
                None => Some(LoadingVm::new("Loading the model…")),
            },
        },
        action: action(state, name, shell(ShellCmd::SetPage(page))),
        close: Some(
            action(state, format!("Close {name}"), shell(ShellCmd::CloseDocument(document.id)))
                .with_icon(IconId::X),
        ),
    }
}

/// What files dragged over the window are told: NC programs and a project, by the extensions
/// Import… and Open take.
fn drop_target(state: &AppState) -> DropVm {
    let extensions = NC_PROGRAMS.extensions.iter().chain(state.workspace.project_kind.extensions);
    let kinds: Vec<String> = extensions.map(|extension| format!(".{extension}")).collect();
    DropVm {
        empty: EmptyVm::new("Drop NC files or a project")
            .with_icon(IconId::Upload)
            .with_description(kinds.join(" · ")),
    }
}

/// A menu item's label: Undo and Redo name the step they would take.
fn menu_label(state: &AppState, label: &'static str, command: &Command) -> String {
    let history = &state.workspace.history;
    let step = match command {
        Command::Undo => history.undo_step(),
        Command::Redo => history.redo_step(),
        _ => None,
    };
    match step {
        Some(step) => format!("{label} {}", step.label),
        None => label.to_owned(),
    }
}

fn menus(state: &AppState) -> Vec<MenuVm> {
    let mac = cfg!(target_os = "macos");
    let mut menus: Vec<MenuVm> = Vec::new();
    for spec in catalog() {
        let (Some(title), Some(command)) = (spec.menu, spec.command()) else { continue };
        let entry = MenuEntryVm::Action {
            action: action(state, menu_label(state, spec.label, &command), command),
            shortcut: spec.shortcut.map(|shortcut| shortcut.label(mac)),
        };
        match menus.iter_mut().find(|menu| menu.title == title) {
            Some(menu) => menu.entries.push(entry),
            None => menus.push(MenuVm { title, entries: vec![entry] }),
        }
    }
    menus
}

impl ShellVm {
    /// The catalog's keyboard shortcuts, those with more modifiers first (⇧⌘S before ⌘S, which
    /// would match it too): Stop's works while typing and always emits; any other emits only
    /// while its menu item or tab is enabled (the app turns a refusal into a notice otherwise).
    pub fn shortcuts(&self) -> Vec<ShortcutVm> {
        let mut shortcuts: Vec<ShortcutVm> = catalog()
            .iter()
            .filter_map(|spec| {
                let (shortcut, command) = (spec.shortcut?, spec.command()?);
                let stop = command == Command::Machine(MachineCmd::Stop);
                let enabled = stop || self.shows_enabled(&command);
                Some(ShortcutVm { shortcut, command, while_typing: stop, enabled })
            })
            .collect();
        shortcuts.sort_by_key(|vm| {
            let m = vm.shortcut.modifiers;
            std::cmp::Reverse(m.command as u8 + m.shift as u8 + m.alt as u8)
        });
        shortcuts
    }

    /// Whether the shell shows `command` enabled: its menu item's or tab's availability, else yes.
    fn shows_enabled(&self, command: &Command) -> bool {
        let items = self.menus.iter().flat_map(|menu| &menu.entries).filter_map(|entry| match entry {
            MenuEntryVm::Action { action, .. } => Some(action),
            _ => None,
        });
        let tabs = self.tabs.iter().map(|tab| &tab.action);
        items.chain(tabs).find(|action| action.command == *command).is_none_or(|action| action.enabled())
    }

    /// What releasing a side panel's edge at `width` emits.
    pub fn panel_width_command(panel: PanelId, width: f32) -> Command {
        shell(ShellCmd::SetPanelWidth { panel, width })
    }
}
