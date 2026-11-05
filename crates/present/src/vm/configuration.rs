//! The firmware configuration's view models (P13): the Device row and its editor dialog.

use std::sync::Arc;

use openspindle_app::{Command, MachineCmd};
use openspindle_ports::{ConfigurationChange, WriteConfigurationRequest};

use super::{
    ActionVm, AlertVm, Availability, ConfirmVm, HeaderVm, LoadingVm, Severity, StatusLineVm, Submit, SubmitVm,
};

/// The Device page's Firmware configuration card: its title, and Open at its end, which opens the
/// editor and then reads the file; available while the configuration can be read.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationVm {
    pub header: HeaderVm,
}

/// The firmware configuration editor: a copy of the file bound to the connection it was read
/// on, written only by Save.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationDialogVm {
    /// "Firmware Configuration", over the connected machine's name.
    pub header: HeaderVm,
    /// Why the last read or save failed.
    pub failure: Option<AlertVm>,
    /// The connection changed since the text was read.
    pub connection_changed: Option<AlertVm>,
    /// The read, in place of the text before there is one.
    pub loading: Option<LoadingVm>,
    /// Why there is no text and it cannot be read.
    pub status: Option<StatusLineVm>,
    pub file: Option<ConfigurationFileVm>,
    /// "Reload" ("Reading…"): reads the file again. It, Close and Save wait (pending) while a read
    /// or save is under way.
    pub reload: ActionVm,
    pub close: ActionVm,
    pub save: SubmitVm<ConfigurationSave>,
    /// "Discard Unsaved Changes?" before closing over edits: Keep Editing, then Discard Changes,
    /// which closes.
    pub discard_close: ConfirmVm,
    /// The same before reloading over edits: Discard Changes reloads.
    pub discard_reload: ConfirmVm,
}

/// The file's text, as the editor shows and edits it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationFileVm {
    /// The saved text with `\n` line ends, as the editor shows it.
    pub content: Arc<str>,
    /// Changes whenever a read or save replaces the text, so an edit of an older text is
    /// dropped.
    pub key: String,
    /// Whether it can be changed; refused (a read or save is under way, the machine takes no
    /// changes) it is shown, and selectable, but not editable.
    pub editable: Availability,
    /// The status under the text once the last save went through.
    pub saved: Option<StatusLineVm>,
    /// The status under the text while it differs from the saved one.
    pub unsaved: StatusLineVm,
}

/// Save ("Saving…"): writes the editor's text, once it differs from the saved one and has no
/// problem.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigurationSave {
    /// A read or save is under way: it waits.
    pending: bool,
    /// The saved text, `\n` line ends; None before it was read.
    saved: Option<Arc<str>>,
    /// The version and connection the text was read from; None before it was read.
    target: Option<SaveTarget>,
}

#[derive(Clone, Debug, PartialEq)]
struct SaveTarget {
    revision: String,
    connection_id: String,
    /// The file has Windows line ends, which the saved text keeps.
    crlf: bool,
}

impl ConfigurationSave {
    pub(crate) fn new(
        pending: bool,
        saved: Option<Arc<str>>,
        target: Option<(String, String, bool)>,
    ) -> Self {
        Self {
            pending,
            saved,
            target: target.map(|(revision, connection_id, crlf)| SaveTarget {
                revision,
                connection_id,
                crlf,
            }),
        }
    }
}

impl Submit for ConfigurationSave {
    /// The editor's text, `\n` line ends.
    type Input = str;

    /// Waiting while a read or save is under way, then until the text is changed and has no
    /// problem.
    fn refusal(&self, text: &str) -> Option<String> {
        if self.pending {
            return Some("The configuration is being read or saved.".to_owned());
        }
        if self.saved.as_deref().is_none_or(|saved| saved == text) {
            return Some("No unsaved changes.".to_owned());
        }
        self.problem(text).map(str::to_owned)
    }

    /// What saving `text` emits; None before the file was read.
    fn command(&self, text: &str) -> Option<Command> {
        let target = self.target.as_ref()?;
        let content = match target.crlf {
            true => text.replace('\n', "\r\n"),
            false => text.to_owned(),
        };
        Some(Command::Machine(MachineCmd::WriteConfiguration(WriteConfigurationRequest {
            change: ConfigurationChange::Content { content },
            revision: target.revision.clone(),
            connection_id: target.connection_id.clone(),
        })))
    }
}

impl SubmitVm<ConfigurationSave> {
    /// What is wrong with `text` as a configuration; the editor shows it under the text and Save
    /// waits.
    pub fn problem(&self, text: &str) -> Option<StatusLineVm> {
        self.target().problem(text).map(|problem| StatusLineVm::new(Severity::Error, problem))
    }
}

impl ConfigurationSave {
    /// What is wrong with `text` as a configuration (the contract's
    /// `validate_configuration_content`); the editor shows it under the text and Save waits.
    pub fn problem(&self, text: &str) -> Option<&'static str> {
        if text.is_empty() {
            return Some("The configuration cannot be empty.");
        }
        let content = match self.target.as_ref().is_some_and(|target| target.crlf) {
            true => std::borrow::Cow::Owned(text.replace('\n', "\r\n")),
            false => std::borrow::Cow::Borrowed(text),
        };
        if content.encode_utf16().count() > CONFIGURATION_MAX_BYTES {
            return Some("The configuration is too large.");
        }
        if content.len() > CONFIGURATION_MAX_BYTES {
            return Some("The configuration must be at most 256 KiB.");
        }
        let control = |c: char| c == '\u{7f}' || (c < ' ' && !matches!(c, '\t' | '\n' | '\r'));
        if content.chars().any(control) {
            return Some("Remove control characters from the configuration.");
        }
        let setting = |line: &str| {
            let words = line.split('#').next().unwrap_or("");
            words.split_whitespace().nth(1).is_some()
        };
        match content.lines().any(setting) {
            true => None,
            false => Some("The configuration needs at least one setting."),
        }
    }
}

/// The largest configuration the machine takes, bytes (the contract's).
const CONFIGURATION_MAX_BYTES: usize = 256 * 1024;
