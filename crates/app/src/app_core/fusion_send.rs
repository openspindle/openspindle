//! Send to OpenSpindle (rust-egui/fusion-send.md): a Fusion setup the user sends from Autodesk Fusion's
//! CAM browser comes as its send id, from the add-in's offer (`FusionStatus.send`). The offer
//! does not act by itself: the id is confirmed with the add-in, then the user is asked whether to
//! update the project the Fusion document links (opening it when it is not the open one) or to
//! import the setup into a new project. The setup comes split by toolpath; a new project is saved
//! where the user says, then linked in the Fusion document.

use openspindle_ports::host::FusionModel;
use openspindle_ports::{FusionLink, FusionReason, Outline};
use std::path::{Path, PathBuf};

use openspindle_ports::host::{
    FusionFixtureSendRequest, FusionSendRequest, ImportFile, ImportTarget, ModelInfo, NotificationAnswer,
    SystemNotification,
};

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::state::{FusionFixtureFlow, FusionSendFlow, SendCase, SendPhase};

const EXPIRED: FusionReason = FusionReason::SendExpired;
const NOT_WAITING: FusionReason = FusionReason::SetupNotWaiting;
const FIXTURE_NOT_WAITING: FusionReason = FusionReason::FixtureNotWaiting;

/// Whether `path` is a project file there: a file named as one (`.stpnc`).
fn project_at(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("stpnc"))
        && std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Whether two paths are the same file, as the file system resolves them.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Which project a send goes to: the open one when it `holds` the send's Fusion document, saved or
/// not; else from its link and the open project's file. A link to what is no project file there
/// (missing, unreadable, another kind) is no link. Reads the file system: off the UI thread.
fn case_of(link: Option<PathBuf>, open: Option<PathBuf>, holds: bool) -> SendCase {
    if holds {
        return SendCase::UpdateOpen { path: open };
    }
    match link.filter(|path| project_at(path)) {
        Some(path) if open.as_deref().is_some_and(|open| same_file(open, &path)) => {
            SendCase::UpdateOpen { path: Some(path) }
        }
        Some(path) => SendCase::OpenAndUpdate { path },
        None => SendCase::New,
    }
}

/// Whether the open project has an operation of Fusion document `document`.
fn holds_document(outline: &Outline, document: Option<&str>) -> bool {
    let of_document = |link: &FusionLink| document.is_some() && link.document_id.as_deref() == document;
    outline
        .setups
        .iter()
        .flat_map(|plate| &plate.operations)
        .any(|item| item.fusion.as_ref().is_some_and(of_document))
}

/// The project a send's document links: its own link, else where this session sent it.
fn link_of(
    request: &FusionSendRequest,
    links: &std::collections::HashMap<String, PathBuf>,
) -> Option<PathBuf> {
    request.project.clone().or_else(|| request.document_id.as_ref().and_then(|id| links.get(id).cloned()))
}

impl Core {
    /// A send by its id, from a link or the add-in's offer: confirmed with the add-in, then
    /// asked about. A send while not paired waits for the pairing, which the Fusion dialog asks.
    pub(super) fn fusion_send_offered(&mut self, id: String) {
        // A fixture the add-in confirmed (Send Fixture to OpenSpindle) goes to the library.
        let fixture = self.state.fusion.status.fixture_send.clone().filter(|send| send.id == id);
        if let Some(request) = fixture {
            return self.fusion_fixture_offered(request);
        }
        let fusion = &self.state.fusion;
        if fusion.send.as_ref().is_some_and(|flow| flow.request.id == id)
            || fusion.send_verifying.as_deref() == Some(id.as_str())
        {
            return;
        }
        if fusion.send.as_ref().is_some_and(|flow| !matches!(flow.phase, SendPhase::Confirming)) {
            return self.refuse_with(FusionReason::SetupBeingImported);
        }
        if !fusion.status.connected {
            self.state.fusion.send_waiting = Some(id);
            if self.state.shell.dialog.is_none() {
                self.state.shell.dialog = Some(Dialog::Fusion);
            }
            return self.notice(NoticeLevel::Info, FusionReason::SentWhileDisconnected);
        }
        self.state.fusion.send_verifying = Some(id.clone());
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        let open = self.state.workspace.file.clone();
        let links = self.state.fusion.send_links.clone();
        let outline = self.state.workspace.outline.clone();
        self.spawn(async move {
            let result = match fusion.send_info(id.clone()).await {
                Ok(request) => {
                    let link = link_of(&request, &links);
                    let holds = holds_document(&outline, request.document_id.as_deref());
                    let case = tokio::task::spawn_blocking(move || case_of(link, open, holds))
                        .await
                        .unwrap_or(SendCase::New);
                    Ok((request, case))
                }
                Err(error) => Err(error.to_string()),
            };
            inbox.post(Event::Done(Box::new(move |core| core.fusion_send_verified(id, result)))).await;
        });
    }

    /// The add-in confirmed the send (or not): it waits for the user's answer, its confirm shown
    /// once no other dialog is, until it expires.
    fn fusion_send_verified(&mut self, id: String, result: Result<(FusionSendRequest, SendCase), String>) {
        if self.state.fusion.send_verifying.as_deref() == Some(id.as_str()) {
            self.state.fusion.send_verifying = None;
        }
        let (request, case) = match result {
            Ok(verified) => verified,
            Err(error) => {
                return self.notice(NoticeLevel::Error, FusionReason::SetupNotTaken { error });
            }
        };
        if request.expires_at <= unix_ms() {
            return self.notice(NoticeLevel::Info, EXPIRED);
        }
        if self.state.fusion.send.as_ref().is_some_and(|flow| !matches!(flow.phase, SendPhase::Confirming)) {
            return;
        }
        if let Some(previous) = self.state.fusion.send.take()
            && self.state.shell.dialog == Some(Dialog::FusionSend(previous.request.id.clone()))
        {
            self.state.shell.dialog = None;
        }
        let wait = Duration::from_millis(request.expires_at.saturating_sub(unix_ms()));
        // A send Update from Fusion asked for, to the open project: taken as asked.
        let asked = self.state.fusion.resend.iter().position(|(document, setup)| {
            *document == request.document_id && Some(*setup) == request.setup_id
        });
        let asked = asked.filter(|_| matches!(case, SendCase::UpdateOpen { .. }));
        self.state.fusion.send = Some(FusionSendFlow { request, case, phase: SendPhase::Confirming });
        if let Some(index) = asked {
            self.state.fusion.resend.remove(index);
            return self.fusion_send_confirm(id);
        }
        if self.state.shell.dialog.is_none() {
            self.state.shell.dialog = Some(Dialog::FusionSend(id));
        }
        self.state.shell.attention += 1;
        if let Some(flow) = &self.state.fusion.send {
            let request = &flow.request;
            self.services.notifications.notify(SystemNotification {
                id: request.id.clone(),
                title: "Setup sent from Autodesk Fusion".to_owned(),
                body: format!("{} of {}", request.setup_name, request.document_name),
            });
        }
        // Woken at the expiry, which closes the confirm.
        let waker = self.waker.clone();
        self.spawn(async move {
            tokio::time::sleep(wait).await;
            waker();
        });
    }

    /// The user takes the send: which project it goes to is checked again, then it is opened
    /// or made and the setup imported.
    pub(super) fn fusion_send_confirm(&mut self, id: String) {
        let Some(flow) = &self.state.fusion.send else { return self.refuse_with(NOT_WAITING) };
        if flow.request.id != id || !matches!(flow.phase, SendPhase::Confirming) {
            return self.refuse_with(NOT_WAITING);
        }
        if flow.expired(unix_ms()) {
            self.end_fusion_send(&id);
            return self.notice(NoticeLevel::Error, EXPIRED);
        }
        if self.state.shell.dialog == Some(Dialog::FusionSend(id.clone())) {
            self.state.shell.dialog = None;
        }
        let link = link_of(&flow.request, &self.state.fusion.send_links);
        let holds = holds_document(&self.state.workspace.outline, flow.request.document_id.as_deref());
        if let Some(flow) = &mut self.state.fusion.send {
            flow.phase = SendPhase::Checking;
        }
        let open = self.state.workspace.file.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let case = tokio::task::spawn_blocking(move || case_of(link, open, holds))
                .await
                .unwrap_or(SendCase::New);
            inbox.post(Event::Done(Box::new(move |core| core.fusion_send_checked(id, case)))).await;
        });
    }

    /// Goes on with the send to the project `case` says, as Open and New would: asking about
    /// unsaved changes first, and only where they may.
    fn fusion_send_checked(&mut self, id: String, case: SendCase) {
        let Some(flow) = &mut self.state.fusion.send else { return };
        if flow.request.id != id || !matches!(flow.phase, SendPhase::Checking) {
            return;
        }
        flow.case = case.clone();
        let before = self.state.workspace.doc.clone();
        let (pending, phase) = match case {
            SendCase::UpdateOpen { .. } => return self.start_send_import(),
            SendCase::OpenAndUpdate { path } => {
                (Pending::Open(Some(path.clone())), SendPhase::Opening { path, before })
            }
            SendCase::New => (Pending::New, SendPhase::Creating { before }),
        };
        let cmd = match &pending {
            Pending::Open(path) => ProjectCmd::Open(path.clone()),
            _ => ProjectCmd::New,
        };
        let availability = self.availability(&Command::Project(cmd));
        if !availability.allowed {
            self.end_fusion_send(&id);
            return self.refuse(availability);
        }
        if let Some(flow) = &mut self.state.fusion.send {
            flow.phase = phase;
        }
        self.unless_unsaved(pending);
    }

    /// Posts each of the send's programs (a setup's, or one per tool of a setup the add-in posts
    /// so), reads its setup's part (`send_part`), and plans importing them split by toolpath (into the setup the
    /// setup was sent to before, or a new one; each Fusion setup a setup); a plan that asks nothing
    /// applies at once.
    fn start_send_import(&mut self) {
        let Some(flow) = &mut self.state.fusion.send else { return };
        flow.phase = SendPhase::Importing;
        let id = flow.request.id.clone();
        let document = flow.request.document_id.clone().map(|id| (id, flow.request.document_name.clone()));
        let names: Vec<String> = match flow.request.setups.is_empty() {
            true => vec![flow.request.setup_name.clone()],
            false => flow.request.setups.iter().map(|setup| setup.name.clone()).collect(),
        };
        // The Fusion setup each program belongs to; a send of one program is of one setup.
        let setup_ids: Vec<Option<i64>> = match flow.request.setups.is_empty() {
            true => vec![flow.request.setup_id],
            false => flow.request.setups.iter().map(|setup| Some(setup.setup_id)).collect(),
        };
        let doing = match names.as_slice() {
            [name] => ProgressReason::Posting { name: name.clone() },
            _ => ProgressReason::PostingSetups { count: names.len() },
        };
        self.show_import();
        self.start_work(Work::Import, doing);
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.start_plan(ImportTarget::FusionSetup, move || async move {
            let mut files = Vec::with_capacity(names.len());
            let mut unread = Vec::new();
            // A setup's part is read once, for the first of its programs, and shared by the rest.
            let mut parts: Vec<(i64, Option<FusionModel>)> = Vec::new();
            for (setup, name) in names.iter().enumerate() {
                let posted =
                    fusion.send_program(id.clone(), setup).await.map_err(|error| match names.len() {
                        1 => error.to_string(),
                        _ => format!("{name}: {error}"),
                    })?;
                let known = setup_ids[setup].and_then(|key| {
                    parts.iter().find(|(read, _)| *read == key).map(|(_, model)| model.clone())
                });
                let model = match known {
                    Some(model) => model,
                    None => {
                        let model = match fusion.send_part(id.clone(), setup).await {
                            Ok(model) => model,
                            Err(error) => {
                                unread.push(format!(
                                    "The part of the Fusion setup {name} could not be read: {error}"
                                ));
                                None
                            }
                        };
                        if let Some(key) = setup_ids[setup] {
                            parts.push((key, model.clone()));
                        }
                        model
                    }
                };
                files.push(ImportFile {
                    name: posted.file_name,
                    bytes: Arc::from(posted.nc.as_bytes()),
                    fusion: Some(posted.program),
                    model,
                    sidecar: posted.sidecar,
                });
            }
            // Every program posted: the document is one imported from.
            let imported = document.into_iter().collect();
            inbox.post(Event::Done(Box::new(move |core| core.remember_documents(imported)))).await;
            Ok((files, unread))
        });
    }

    /// The send's import applied (`carry_out`): an opened project the Fusion document does not
    /// link yet is linked now; a new project stays unsaved until the user saves it.
    pub(super) fn fusion_send_imported(&mut self) {
        let Some(flow) = &self.state.fusion.send else { return };
        if !matches!(flow.phase, SendPhase::Importing) {
            return;
        }
        let id = flow.request.id.clone();
        match self.state.workspace.file.clone() {
            None => self.end_fusion_send(&id),
            Some(path) => {
                let linked = flow.request.project.as_deref().is_some_and(|project| same_file(project, &path));
                match linked {
                    true => self.end_fusion_send(&id),
                    false => self.link_fusion_send(id, path),
                }
            }
        }
    }

    /// The project the send went to, saved at `path`: kept in the setup's Fusion document (and
    /// for this session), so its next sends open or update it. A failed link leaves it saved.
    pub(super) fn link_fusion_send(&mut self, id: String, path: PathBuf) {
        let Some(flow) = &self.state.fusion.send else { return };
        if flow.request.id != id {
            return;
        }
        if let Some(document) = &flow.request.document_id {
            self.state.fusion.send_links.insert(document.clone(), path.clone());
        }
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        let linking = id.clone();
        self.spawn(async move {
            if let Err(error) = fusion.link_send(linking, path).await {
                let message = FusionReason::LinkNotStored { error: error.to_string() };
                inbox
                    .post(Event::Done(Box::new(move |core| core.notice(NoticeLevel::Warning, message))))
                    .await;
            }
        });
        self.end_fusion_send(&id);
    }

    /// A fixture sent from Autodesk Fusion: the user is asked whether to add it to the fixture
    /// library, or to update the fixture of its name there, until it expires.
    fn fusion_fixture_offered(&mut self, request: FusionFixtureSendRequest) {
        let fusion = &self.state.fusion;
        if fusion.fixture_send.as_ref().is_some_and(|flow| flow.request.id == request.id) {
            return;
        }
        if fusion.fixture_send.as_ref().is_some_and(|flow| flow.taking) {
            return self.refuse_with(FusionReason::FixtureBeingAdded);
        }
        if request.expires_at <= unix_ms() {
            return self.notice(NoticeLevel::Info, EXPIRED);
        }
        if let Some(previous) = self.state.fusion.fixture_send.take()
            && self.state.shell.dialog == Some(Dialog::FusionSend(previous.request.id.clone()))
        {
            self.state.shell.dialog = None;
        }
        let id = request.id.clone();
        let wait = Duration::from_millis(request.expires_at.saturating_sub(unix_ms()));
        let existing = self.fixture_named(&request.key);
        self.state.fusion.fixture_send = Some(FusionFixtureFlow { request, existing, taking: false });
        if self.state.shell.dialog.is_none() {
            self.state.shell.dialog = Some(Dialog::FusionSend(id));
        }
        self.state.shell.attention += 1;
        if let Some(flow) = &self.state.fusion.fixture_send {
            let request = &flow.request;
            self.services.notifications.notify(SystemNotification {
                id: request.id.clone(),
                title: "Fixture sent from Autodesk Fusion".to_owned(),
                body: format!("{} of {}", request.name, request.document_name),
            });
        }
        let waker = self.waker.clone();
        self.spawn(async move {
            tokio::time::sleep(wait).await;
            waker();
        });
    }

    /// The user's own model of the Models library found by `key` (`ModelInfo::key`), which a
    /// fixture sent from Fusion of that name updates.
    pub(super) fn fixture_named(&self, key: &str) -> Option<String> {
        let list = self.state.model_library.list.as_ref()?;
        list.iter().find(|model| !model.bundled && model.key == key).map(|model| model.id.clone())
    }

    /// The user takes the fixture: its tree is read from Fusion and kept in the Models library,
    /// each part's mesh and the model it is, as the fixture of its name (or a new one).
    pub(super) fn fusion_fixture_confirm(&mut self, id: String) {
        let Some(flow) = &self.state.fusion.fixture_send else {
            return self.refuse_with(FIXTURE_NOT_WAITING);
        };
        if flow.taking {
            return self.refuse_with(FIXTURE_NOT_WAITING);
        }
        if flow.expired(unix_ms()) {
            self.end_fusion_send(&id);
            return self.notice(NoticeLevel::Error, EXPIRED);
        }
        if self.state.model_library.list.is_none() {
            return self.refuse_with(FusionReason::LibraryLoading);
        }
        // Its confirm stays open, waiting, until the fixture is kept (`end_fusion_send`).
        let name = flow.request.name.clone();
        if let Some(flow) = &mut self.state.fusion.fixture_send {
            flow.taking = true;
        }
        let task = self.new_task(&format!("Add {name} from Autodesk Fusion"));
        let (fusion, models, inbox) =
            (self.services.fusion.clone(), self.services.models.clone(), self.inbox.clone());
        let sending = id.clone();
        self.spawn(async move {
            let result = async {
                let tree = fusion.send_tree(sending).await.map_err(|error| error.to_string())?;
                models.keep_sent(tree).await.map_err(|error| error.to_string())
            }
            .await;
            inbox.post(Event::Done(Box::new(move |core| core.fusion_fixture_read(id, task, result)))).await;
        });
    }

    /// The sent fixture read and kept as a model: the Models library reads the store again.
    fn fusion_fixture_read(&mut self, id: String, task: TaskId, result: Result<ModelInfo, String>) {
        let updated = self.state.fusion.fixture_send.as_ref().is_some_and(|flow| flow.existing.is_some());
        match result {
            Ok(model) => {
                self.finish_task(task, TaskStatus::Succeeded);
                let done = match updated {
                    true => format!("{} is updated in the Models library.", model.name),
                    false => format!("{} is in the Models library.", model.name),
                };
                self.notice(NoticeLevel::Info, done);
                self.list_models();
            }
            Err(error) => {
                self.finish_task(task, TaskStatus::Failed(error.clone().into()));
                self.notice(NoticeLevel::Error, FusionReason::FixtureNotAdded { error });
            }
        }
        self.end_fusion_send(&id);
    }

    /// Done with send `id`, taken or not: the add-in forgets it, and its confirm closes.
    pub(super) fn end_fusion_send(&mut self, id: &str) {
        self.services.notifications.withdraw(id);
        if self.state.fusion.send.as_ref().is_some_and(|flow| flow.request.id == id) {
            self.state.fusion.send = None;
        }
        if self.state.fusion.fixture_send.as_ref().is_some_and(|flow| flow.request.id == id) {
            self.state.fusion.fixture_send = None;
        }
        if self.state.shell.dialog == Some(Dialog::FusionSend(id.to_owned())) {
            self.state.shell.dialog = None;
        }
        self.services.fusion.dismiss_send(id.to_owned());
    }

    /// The user's answer to a send's notification: Open brings the window forward on the send's
    /// question; Not now declines the send, as its question's button does.
    pub(super) fn notification_answered(&mut self, id: String, answer: NotificationAnswer) {
        if self.machine_notification_answered(&id, answer) {
            return;
        }
        let waiting = self.state.fusion.send.as_ref().is_some_and(|flow| flow.request.id == id)
            || self.state.fusion.fixture_send.as_ref().is_some_and(|flow| flow.request.id == id);
        if !waiting {
            return;
        }
        match answer {
            NotificationAnswer::Open => {
                if self.state.shell.dialog.is_none() {
                    self.state.shell.dialog = Some(Dialog::FusionSend(id));
                }
                self.state.shell.attention += 1;
            }
            NotificationAnswer::Dismiss => self.dispatch(Command::Import(ImportCmd::FusionSendDismiss(id))),
        }
        self.bump();
    }

    /// Each pump: a send waiting for the pairing is asked for once paired; the confirm shows
    /// once no other dialog does, and closes at the expiry; an opened or new project goes on
    /// with the import, and one the user declined (or that failed) ends the send.
    pub(super) fn fusion_send_tick(&mut self) {
        if self.state.fusion.status.connected
            && let Some(id) = self.state.fusion.send_waiting.take()
        {
            self.fusion_send_offered(id);
        }
        if let Some(flow) = &self.state.fusion.fixture_send
            && !flow.taking
        {
            let id = flow.request.id.clone();
            if flow.expired(unix_ms()) {
                self.end_fusion_send(&id);
                self.notice(NoticeLevel::Info, EXPIRED);
            } else if self.state.shell.dialog.is_none() && self.state.fusion.send.is_none() {
                self.state.shell.dialog = Some(Dialog::FusionSend(id));
            }
        }
        let Some(flow) = &self.state.fusion.send else { return };
        let id = flow.request.id.clone();
        let workspace = &self.state.workspace;
        let waiting = self.state.work.first(&[Work::OpenProject, Work::SaveProject]).is_some()
            || matches!(self.state.shell.dialog, Some(Dialog::UnsavedChanges(_)));
        match &flow.phase {
            SendPhase::Confirming if flow.expired(unix_ms()) => {
                self.end_fusion_send(&id);
                self.notice(NoticeLevel::Info, EXPIRED);
            }
            SendPhase::Confirming if self.state.shell.dialog.is_none() => {
                self.state.shell.dialog = Some(Dialog::FusionSend(id));
            }
            SendPhase::Opening { path, before } if !waiting => {
                let opened = !workspace.doc.same(before) && workspace.file.as_deref() == Some(path.as_path());
                match opened {
                    true => self.start_send_import(),
                    false => self.end_fusion_send(&id),
                }
            }
            SendPhase::Creating { before } if !waiting => {
                match !workspace.doc.same(before) && workspace.file.is_none() {
                    true => self.start_send_import(),
                    false => self.end_fusion_send(&id),
                }
            }
            // Planned with nothing to ask applies at once; the wizard's cancel, or a plan that
            // failed, leaves no import waiting.
            SendPhase::Importing
                if !self.state.work.is(&Work::Import)
                    && self.state.import.plan.is_none()
                    && self.state.shell.dialog != Some(Dialog::Import) =>
            {
                self.end_fusion_send(&id);
            }
            _ => {}
        }
    }
}
