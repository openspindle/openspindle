//! The firmware configuration: the Device row and its editor.

use openspindle_app::{
    AppState, Command, ConfigurationTarget, Dialog, MachineCmd, ShellCmd, availability, writable,
};

use super::{action, close, shell};
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AlertVariantVm, AlertVm, ConfigurationDialogVm, ConfigurationFileVm, ConfigurationSave,
    ConfigurationVm, ConfirmVm, HeaderVm, LoadingVm, Severity, StatusLineVm, SubmitVm, reason_of,
};

const READ: Command = Command::Machine(MachineCmd::ReadConfiguration);

pub(super) fn vm(state: &AppState) -> ConfigurationVm {
    let read = availability(state, &READ);
    let mut open = action(state, "Open", shell(ShellCmd::OpenDialog(Dialog::DeviceConfiguration)));
    // Opened while it is read, the dialog shows the read.
    if !read.pending {
        open.availability = read.clone().into();
    }
    if read.allowed {
        open = open.then(READ);
    }
    ConfigurationVm { header: HeaderVm::new("Firmware Configuration").with_action(open) }
}

pub(super) fn dialog(state: &AppState) -> ConfigurationDialogVm {
    let view = &state.configuration;
    let connection = &state.machine.snapshot.connection;
    let reading = view.reading(&state.tasks);
    let saving = view.writing(&state.tasks);
    let busy = reading || saving;
    let read: Availability = availability(state, &READ).into();
    let configuration = view.configuration.as_ref();
    let changed_connection =
        configuration.is_some_and(|c| connection.id.as_deref() != Some(c.connection_id.as_str()));
    let write: Availability = writable(state, &ConfigurationTarget::Text).into();
    let loading = (configuration.is_none() && read.pending)
        .then(|| LoadingVm::new(reason_of(&read).unwrap_or_default()));
    let status = match (configuration, read.pending) {
        (None, false) => read.reason.clone().filter(|_| !read.allowed),
        _ => None,
    }
    .map(|reason| StatusLineVm::new(Severity::Info, reason));
    let file = configuration.zip(view.text()).map(|(c, (text, _))| ConfigurationFileVm {
        content: text.clone(),
        key: format!("{}:{}:{}", c.connection_id, c.revision, c.fetched_at),
        editable: editable(state, reading, saving),
        saved: match view.saved {
            Some(true) => Some("Configuration saved. Restart the machine to apply it."),
            Some(false) => Some("Configuration saved."),
            None => None,
        }
        .map(|saved| StatusLineVm::new(Severity::Info, saved)),
        unsaved: StatusLineVm::new(Severity::Info, "Unsaved Changes"),
    });
    let saved = file.as_ref().map(|file| file.content.clone());
    let target = configuration
        .zip(view.text())
        .map(|(c, (_, crlf))| (c.revision.clone(), c.connection_id.clone(), crlf));
    let reload = action(state, "Reload", READ);
    let close = close(state).refused_for(match (reading, saving) {
        (true, _) => Some("Wait for the configuration to be read."),
        (false, true) => Some("Wait for the configuration to be saved."),
        (false, false) => None,
    });
    let mut header = HeaderVm::new("Firmware Configuration");
    if let Some(device) = &connection.device {
        header = header.with_description(device.name.clone());
    }
    let alert =
        |variant, text: &str| AlertVm { variant, description: Some(text.to_owned()), ..AlertVm::default() };
    ConfigurationDialogVm {
        header,
        failure: view.error.as_deref().map(|error| alert(AlertVariantVm::Destructive, error)),
        connection_changed: changed_connection.then(|| {
            alert(AlertVariantVm::Default, "The connection changed. Reload the configuration before saving.")
        }),
        loading,
        status,
        file,
        discard_close: discard(state, &close),
        discard_reload: discard(state, &reload),
        reload,
        close,
        save: SubmitVm::new(
            "Save",
            match saving {
                true => Availability::pending("Saving configuration…"),
                false => write,
            },
            ConfigurationSave::new(busy, saved, target),
        ),
    }
}

/// "Discard Unsaved Changes?": Keep Editing, which only goes back to the editor, and Discard
/// Changes, which does what `proceed` does.
fn discard(state: &AppState, proceed: &ActionVm) -> ConfirmVm {
    ConfirmVm {
        title: "Discard Unsaved Changes?".to_owned(),
        body: String::new(),
        actions: vec![
            ActionVm { label: "Keep Editing".to_owned(), ..super::cancel(state) },
            ActionVm { label: "Discard Changes".to_owned(), ..proceed.clone() },
        ],
        destructive: true,
        outside_closes: true,
    }
}

/// Whether the text can be changed: not while it is read or saved, nor while the machine takes no
/// save at all (it is read-only then).
fn editable(state: &AppState, reading: bool, saving: bool) -> Availability {
    match (reading, saving) {
        (true, _) => Availability::unavailable("Reading configuration…"),
        (false, true) => Availability::unavailable("Saving configuration…"),
        (false, false) => state
            .machine
            .snapshot
            .availability_of(openspindle_ports::AvailabilityKey::WriteConfiguration)
            .into(),
    }
}
