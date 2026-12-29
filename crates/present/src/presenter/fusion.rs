//! Autodesk Fusion (P22): the dialog that connects it, setting up the connection or entering
//! the code of its pairing request; and the confirms for what it sends.

use openspindle_app::{AppState, Command, ImportCmd, ShellCmd, pairing};
use openspindle_ports::{
    Edit, OperationOutline, PositionSource, SavedPositionId, SavedPositionOutline, SetupId,
};

use super::install::install_row;
use super::{action, close, shell};
use crate::IconId;
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AlertVariantVm, AlertVm, EmptyVm, FusionFaceVm, FusionPair, FusionPairingVm, FusionSetupVm,
    FusionVm, HeaderVm, InstallRowVm, SubmitVm,
};

/// A destructive alert saying `text`.
fn failure(text: &str) -> AlertVm {
    AlertVm { variant: AlertVariantVm::Destructive, description: Some(text.to_owned()), ..AlertVm::default() }
}

/// The dialog: the code of the add-in's pairing request while it asks to connect, else the
/// add-in's install and how to connect. It closes once the add-in is connected.
pub(super) fn dialog(state: &AppState) -> FusionVm {
    let fusion = &state.fusion;
    let import = |cmd: ImportCmd| Command::Import(cmd);
    if let Some(request) = &fusion.status.request {
        let cancel = action(state, "Cancel", import(ImportCmd::FusionDismissPairing));
        let connect = pairing(state);
        return FusionVm {
            header: HeaderVm::new("Autodesk Fusion wants to connect"),
            close: cancel.clone(),
            face: FusionFaceVm::Pairing(Box::new(FusionPairingVm {
                label: "Connection Code",
                hint: "Enter the six-digit code shown in Autodesk Fusion.",
                request_id: request.request_id.clone(),
                code: connect.clone().into(),
                error: fusion.pairing_error.clone(),
                cancel,
                connect: SubmitVm::new(
                    "Connect",
                    connect.into(),
                    FusionPair { request_id: request.request_id.clone() },
                ),
            })),
        };
    }
    let face = FusionFaceVm::Setup(Box::new(FusionSetupVm {
        add_in: add_in_row(state),
        empty: EmptyVm::new("Autodesk Fusion is not connected").with_icon(IconId::Link2).with_description(
            match fusion.add_in_installed {
                true => "Restart Autodesk Fusion, then click OpenSpindle › Connect to OpenSpindle.",
                false => "Click OpenSpindle › Connect to OpenSpindle in Autodesk Fusion.",
            },
        ),
        error: fusion.status.discovery_error.as_deref().map(failure),
    }));
    FusionVm { header: HeaderVm::new("Autodesk Fusion"), face, close: close(state) }
}

/// OpenSpindle's add-in in Fusion's add-ins folder, as the host last found it.
fn add_in_row(state: &AppState) -> InstallRowVm {
    let found = state.fusion.add_in.as_ref().map(|add_in| (add_in.state, add_in.reason.as_deref()));
    install_row(state, "OpenSpindle Add-In", found, shell(ShellCmd::InstallFusionAddIn), None)
}

/// `action`, pending while what it asked for is under way, `doing` saying what that is.
fn pending(mut action: ActionVm, doing: &str) -> ActionVm {
    action.availability = Availability::pending(doing);
    action
}

/// The confirm for a Fusion setup sent with Send to OpenSpindle: which project it goes to, with
/// the linked project's full path (it comes from the Fusion document), until the send expires.
pub(super) fn send_dialog(state: &AppState, id: &str) -> crate::vm::ConfirmVm {
    use openspindle_app::{SendCase, SendPhase};
    let dismiss = action(state, "Not Now", Command::Import(ImportCmd::FusionSendDismiss(id.to_owned())));
    if let Some(flow) = state.fusion.fixture_send.as_ref().filter(|flow| flow.request.id == id) {
        return fixture_send_dialog(state, flow, dismiss);
    }
    let flow = state.fusion.send.as_ref().filter(|flow| flow.request.id == id);
    let Some(flow) = flow else {
        return crate::vm::ConfirmVm {
            title: "Setup sent from Autodesk Fusion".to_owned(),
            body: "This setup sent from Autodesk Fusion is no longer waiting.".to_owned(),
            actions: vec![dismiss],
            destructive: false,
            outside_closes: false,
        };
    };
    // The send's setups, each once: a setup the add-in posts as several programs (one per tool)
    // is an entry of the send for each.
    let mut setups: Vec<&openspindle_ports::host::FusionSentSetup> = Vec::new();
    for setup in &flow.request.setups {
        if !setups.iter().any(|seen| seen.setup_id == setup.setup_id && seen.name == setup.name) {
            setups.push(setup);
        }
    }
    // The setups' names as Fusion gives them: "Setup Bottom", or "Setup Top, Setup Side and
    // Setup Bottom".
    let setup = match setups.as_slice() {
        [] => flow.request.setup_name.clone(),
        [one] => one.name.clone(),
        setups => {
            let names: Vec<&str> = setups.iter().map(|setup| setup.name.as_str()).collect();
            let (last, rest) = names.split_last().unwrap_or((&"", &[]));
            format!("{} and {last}", rest.join(", "))
        }
    };
    let document = &flow.request.document_name;
    let several = setups.len() > 1;
    let (title, body, confirm) = match &flow.case {
        SendCase::UpdateOpen { path } => (
            format!("Update {} from {setup} in {document}?", super::shell::project_name(state)),
            format!(
                "{} toolpaths' operations take the new NC, new toolpaths are added, and the stock, work origin \
                 and part are set up again, as one change.{}\n\n{}",
                if several { "Each setup's" } else { "Its" },
                if several { " A setup sent for the first time is added." } else { "" },
                path.as_ref().map_or_else(String::new, |path| path.display().to_string())
            ),
            "Update",
        ),
        SendCase::OpenAndUpdate { path } => (
            format!(
                "Open {} and update it from {setup} in {document}?",
                path.file_stem()
                    .map_or_else(|| path.display().to_string(), |stem| stem.to_string_lossy().into_owned())
            ),
            format!(
                "The project {} links opens in place of this one, then takes the {} toolpaths, stock, work origin \
                 and part.\n\n{}",
                document,
                if several { "setups'" } else { "setup's" },
                path.display()
            ),
            "Open and Update",
        ),
        SendCase::New => (
            format!("Import {setup} from {document}?"),
            format!(
                "Import all operations and models in {} as configured from Autodesk Fusion.",
                if several { "these setups" } else { "this setup" }
            ),
            "Import",
        ),
    };
    let take = Command::Import(ImportCmd::FusionSendConfirm(id.to_owned()));
    // The open project's probed coordinates stay, as measurements, unless the user says not.
    let updating = matches!(flow.case, SendCase::UpdateOpen { .. });
    let measured = match updating {
        true => measurements(state, flow.request.document_id.as_deref()),
        false => Vec::new(),
    };
    if !matches!(flow.phase, SendPhase::Confirming) {
        let confirm = pending(action(state, confirm, take), "Importing…");
        return crate::vm::ConfirmVm {
            title,
            body,
            actions: vec![dismiss, confirm],
            destructive: false,
            outside_closes: false,
        };
    }
    let Some((first, rest)) = measured.split_first() else {
        return crate::vm::ConfirmVm {
            title,
            body,
            actions: vec![dismiss, action(state, confirm, take)],
            destructive: false,
            outside_closes: false,
        };
    };
    let remove =
        |position: &SavedPositionId| Command::Edit(Edit::SavedPositionRemove { position: position.clone() });
    let mut discard = action(state, "Discard Measurements", remove(first));
    discard.then.extend(rest.iter().map(remove));
    discard.then.push(take.clone());
    let probed = crate::format::count(measured.len(), "probed coordinate", "probed coordinates");
    crate::vm::ConfirmVm {
        title,
        body: format!("{body}\n\nThis project has {probed} from this document. Keep as measurements?"),
        actions: vec![dismiss, discard, action(state, "Keep Measurements", take)],
        destructive: false,
        outside_closes: false,
    }
}

/// The probed coordinates the open project keeps on setups of Fusion document `document`.
fn measurements(state: &AppState, document: Option<&str>) -> Vec<SavedPositionId> {
    let outline = &state.workspace.outline;
    let of_document = |plate: &SetupId| {
        outline.setup(plate).is_some_and(|plate| {
            let of = |item: &OperationOutline| {
                item.fusion.as_ref().and_then(|link| link.document_id.as_deref()) == document
            };
            document.is_some() && plate.operations.iter().any(of)
        })
    };
    let probed = |position: &&SavedPositionOutline| match &position.source {
        PositionSource::Probed { setup: plate, .. } => of_document(plate),
        PositionSource::Manual => false,
    };
    outline.saved_positions.iter().filter(probed).map(|position| position.id.clone()).collect()
}

/// The confirm for a Fusion design sent with Send Fixture to OpenSpindle: added to the fixture
/// library, or the definition of its name there updated, until the send expires.
fn fixture_send_dialog(
    state: &AppState,
    flow: &openspindle_app::FusionFixtureFlow,
    dismiss: ActionVm,
) -> crate::vm::ConfirmVm {
    let request = &flow.request;
    let name = &request.name;
    // Taken, it is added: Not now cannot stop that.
    let dismiss = dismiss.refused_for(flow.taking.then_some("Wait for the fixture to be added."));
    let listed = state.model_library.list.as_deref().unwrap_or_default();
    let existing = listed.iter().any(|model| !model.bundled && model.key == request.key);
    let (title, body, confirm) = match existing {
        true => (
            format!("Update {name} in the Models library?"),
            format!(
                "Its components, how its jaw slides and its points named os:… come from {} again; its tags and \
                 colour stay. Setups that use it follow.",
                request.document_name
            ),
            "Update in Library",
        ),
        false => (
            format!("Add {name} to the Models library?"),
            format!(
                "A fixture of {}'s components, with how its jaw slides and its points named os:…, as a model of the \
                 Models library.",
                request.document_name
            ),
            "Add to Library",
        ),
    };
    let confirm = action(state, confirm, Command::Import(ImportCmd::FusionSendConfirm(request.id.clone())));
    let confirm = match flow.taking {
        false => confirm,
        true => pending(confirm, &format!("Adding {name} to the Models library…")),
    };
    crate::vm::ConfirmVm {
        title,
        body,
        actions: vec![dismiss, confirm],
        destructive: false,
        outside_closes: false,
    }
}
