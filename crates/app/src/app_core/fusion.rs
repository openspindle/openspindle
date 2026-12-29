//! Autodesk Fusion: the add-in's status, pairing with the code it shows, the designs of its
//! active project (Home's tiles), a design's setups sent at a tile's click, and Update from
//! Fusion, which has a sent setup sent again. A pairing request opens the Fusion dialog when no
//! other dialog is open, and the dialog closes once the add-in is connected; nothing pairs
//! without the user's code. What the add-in sends comes as any Send to OpenSpindle does
//! (`fusion_send`).

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::host::{FusionDocument, FusionStatus};
use openspindle_ports::{FusionReason, HostError, OperationId, ProgressReason};

impl Core {
    /// Follows the add-in's status, from a task on the runtime (where the host's service starts
    /// listening for the add-in).
    pub(super) fn start_fusion(&mut self) {
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.forwarders.push(self.spawn(async move {
            let mut status = fusion.status();
            status.mark_changed();
            while status.changed().await.is_ok() {
                let now = status.borrow_and_update().clone();
                inbox.post(Event::Done(Box::new(move |core| core.fusion_status(now)))).await;
            }
        }));
    }

    fn fusion_status(&mut self, status: FusionStatus) {
        let before = std::mem::replace(&mut self.state.fusion.status, status);
        let connected = self.state.fusion.status.connected;
        let request = self.state.fusion.status.request.as_ref().map(|request| request.request_id.clone());
        let new_request =
            request.is_some() && request != before.request.as_ref().map(|request| request.request_id.clone());
        if connected && !before.connected {
            self.list_fusion_documents();
        }
        if !connected {
            self.state.fusion.documents = None;
        }
        if new_request {
            self.state.fusion.pairing_error = None;
            match &self.state.shell.dialog {
                None => {
                    self.state.fusion.return_to_dialog = false;
                    self.state.shell.dialog = Some(Dialog::Fusion);
                }
                Some(Dialog::Fusion) => self.state.fusion.return_to_dialog = true,
                Some(_) => {}
            }
        }
        if request.is_none() && before.request.is_some() {
            self.state.fusion.cancelling = false;
        }
        // The dialog only connects: once the add-in is connected and asks nothing, it closes.
        if connected && request.is_none() && self.state.shell.dialog == Some(Dialog::Fusion) {
            self.state.shell.dialog = None;
            self.state.fusion.return_to_dialog = false;
        }
        // A setup the add-in offered (Send to OpenSpindle).
        let sent = self.state.fusion.status.send.as_ref().map(|send| send.id.clone());
        if let Some(id) = sent.filter(|id| before.send.as_ref().map(|send| &send.id) != Some(id)) {
            self.fusion_send_offered(id);
        }
        // A fixture the add-in offered (Send Fixture to OpenSpindle).
        let fixture = self.state.fusion.status.fixture_send.as_ref().map(|send| send.id.clone());
        if let Some(id) = fixture.filter(|id| before.fixture_send.as_ref().map(|send| &send.id) != Some(id)) {
            self.fusion_send_offered(id);
        }
    }

    /// Pairs with the request showing, with the code the user typed (kept nowhere else).
    pub(super) fn pair_fusion(&mut self, request_id: String, code: String) {
        self.start_work(Work::FusionPair, MachineReason::Connecting);
        self.state.fusion.pairing_error = None;
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = fusion.pair(request_id, code).await;
            inbox.post(Event::Done(Box::new(move |core| core.fusion_paired(result)))).await;
        });
    }

    fn fusion_paired(&mut self, result: Result<(), HostError>) {
        self.end_work(&Work::FusionPair);
        match result {
            // The status drops the request and says it is connected; the dialog closes.
            Ok(()) => self.state.fusion.return_to_dialog = false,
            Err(error) => self.state.fusion.pairing_error = Some(error.to_string()),
        }
    }

    /// Cancel on a pairing request: dismissed, back to the Fusion dialog if it was opened over
    /// it, else closed.
    pub(super) fn dismiss_fusion_pairing(&mut self) {
        let fusion = &mut self.state.fusion;
        if let Some(request) = fusion.status.request.clone() {
            fusion.cancelling = true;
            self.services.fusion.dismiss_pairing(request.request_id);
        }
        let fusion = &mut self.state.fusion;
        fusion.pairing_error = None;
        if !fusion.return_to_dialog && self.state.shell.dialog == Some(Dialog::Fusion) {
            self.state.shell.dialog = None;
        }
        self.state.fusion.return_to_dialog = false;
    }

    /// Lists the designs of Fusion's active project (Home's Fusion row), unless they are being
    /// listed already; once the add-in has sent a design's setups, while it is asked to.
    pub(super) fn list_fusion_documents(&mut self) {
        if self.state.work.is(&Work::FusionDocuments) || !self.state.fusion.status.connected {
            return;
        }
        // The add-in answers one request at a time: after the send.
        if self.state.work.is(&Work::FusionSendDocument) {
            self.state.fusion.documents_wanted = true;
            return;
        }
        self.state.fusion.documents_wanted = false;
        self.state.fusion.error = None;
        let refresh = Command::Import(ImportCmd::FusionRefresh);
        self.start_work_as(Work::FusionDocuments, refresh, ProgressReason::ReadingFusionDocuments);
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = fusion.documents().await;
            inbox.post(Event::Done(Box::new(move |core| core.fusion_documents_listed(result)))).await;
        });
    }

    fn fusion_documents_listed(&mut self, result: Result<Vec<FusionDocument>, HostError>) {
        self.end_work(&Work::FusionDocuments);
        let fusion = &mut self.state.fusion;
        match result {
            Ok(documents) => fusion.documents = Some(documents),
            // Home says they could not be read; the add-in's words are for the log.
            Err(error) => {
                log::warn!("The Autodesk Fusion documents were not listed: {error}");
                fusion.documents = Some(Vec::new());
                fusion.error = Some(error.to_string().into());
            }
        }
        self.retry_design_pictures();
    }

    /// A design's tile: asks the add-in to send every setup of the design `id` with toolpaths,
    /// as Fusion's Send to OpenSpindle does with none selected, opening it in Fusion first when
    /// it is not open. The send then comes as any other, and is asked about.
    pub(super) fn send_fusion_document(&mut self, id: String) {
        let listed = (self.state.fusion.documents.iter().flatten())
            .find(|document| document.id == id)
            .map(|document| document.name.clone());
        let imported = (self.state.prefs.prefs.imported_documents.iter())
            .find(|document| document.id == id)
            .map(|document| document.name.clone());
        let name = listed.or(imported).unwrap_or_else(|| "the design".to_owned());
        self.start_work(Work::FusionSendDocument, ProgressReason::SendingFromFusion { name: name.clone() });
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            let result = fusion.send_document(id).await;
            inbox.post(Event::Done(Box::new(move |core| core.fusion_document_sent(name, result)))).await;
        });
    }

    /// The add-in has sent the design's setups (they come as a send), or says why not.
    fn fusion_document_sent(&mut self, name: String, result: Result<(), HostError>) {
        self.end_work(&Work::FusionSendDocument);
        if let Err(error) = result {
            let error = error.to_string();
            self.notice(NoticeLevel::Error, FusionReason::DocumentNotSent { name, error });
        }
        // Whether it is open now, and its setups' count.
        self.list_fusion_documents();
    }

    /// Asks the add-in to send the setup `setup` of the document `document` again, as its Send to
    /// OpenSpindle does; the send then comes as any other and is taken without asking.
    fn resend_setup(&mut self, document: Option<String>, setup: i64, name: String) {
        let Some(document_id) = document.clone() else {
            return self.refuse_with(FusionReason::SaveDesignOnce { name });
        };
        self.state.fusion.resend.retain(|(held, id)| !(*held == document && *id == setup));
        self.state.fusion.resend.push((document, setup));
        let fusion = self.services.fusion.clone();
        let inbox = self.inbox.clone();
        self.spawn(async move {
            if let Err(error) = fusion.send_setup(document_id, setup).await {
                let message = format!("{name} was not updated from Autodesk Fusion: {error}");
                inbox.post(Event::Done(Box::new(move |core| core.notice(NoticeLevel::Error, message)))).await;
            }
        });
    }

    /// Update from Fusion: the sent setups the operations came from are each asked for again, as
    /// Fusion's Send to OpenSpindle sends them, and the sends are taken without asking.
    pub(super) fn update_from_fusion(&mut self, operations: Vec<(SetupId, OperationId)>) {
        let outline = &self.state.workspace.outline;
        let mut setups: Vec<(Option<String>, i64, String)> = Vec::new();
        for (plate, operation) in operations {
            let item = outline
                .setup(&plate)
                .and_then(|outline| outline.operations.iter().find(|item| item.id == operation));
            let Some(link) = item.and_then(|item| item.fusion.as_ref()) else { continue };
            if let Some(setup) = link.program_id
                && !setups.iter().any(|(document, id, _)| *document == link.document_id && *id == setup)
            {
                setups.push((link.document_id.clone(), setup, link.program_name.clone()));
            }
        }
        if setups.is_empty() {
            return self.refuse_with(FusionReason::NotFromFusion);
        }
        for (document, setup, name) in setups {
            self.resend_setup(document, setup, name);
        }
    }
}
