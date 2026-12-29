//! The machine's configuration file, as read and saved.

use std::collections::VecDeque;
use std::sync::Arc;

use openspindle_ports::FirmwareConfiguration;

use super::{TaskRecord, TaskStatus};
use crate::policy::TaskId;

#[derive(Clone, Debug, Default)]
pub struct ConfigurationView {
    pub configuration: Option<FirmwareConfiguration>,
    /// The read or write under way: pending only while that task is still Running in `tasks`.
    pub pending: Option<(TaskId, ConfigurationOp)>,
    /// Some(after_restart) after the last successful write; cleared when the next read or write starts.
    pub saved: Option<bool>,
    pub error: Option<String>,
    /// The last write's change and outcome, for fields that show "Saved." or offer Reload.
    pub last_write: Option<(ConfigurationTarget, Result<(), String>)>,
    /// The connection the first read went to: one read per connection, never retried.
    pub(crate) read_for: Option<String>,
    /// `configuration`'s text with `\n` line ends, and whether the file has Windows ones: made
    /// once per read or save, for the editor.
    text: Option<(Arc<str>, bool)>,
}

/// What the configuration's pending task does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigurationOp {
    Read,
    Write(ConfigurationTarget),
}

/// What a write changed: the whole text (the editor), or one key (P08's typed fields), named
/// by the change's field in `ports::ConfigurationChange`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigurationTarget {
    Text,
    Key(String),
}

impl ConfigurationTarget {
    pub const VACUUM_DEFAULT_POWER: &str = "vacuumDefaultPower";
    pub const CAMERA_PICTURE: &str = "cameraPicture";
}

impl ConfigurationView {
    /// The configuration's text as the editor shows it (`\n` line ends), and whether the file
    /// has Windows line ends, which a save keeps.
    pub fn text(&self) -> Option<(&Arc<str>, bool)> {
        self.text.as_ref().map(|(text, crlf)| (text, *crlf))
    }

    /// A read or save returned `configuration`.
    pub(crate) fn set_configuration(&mut self, configuration: FirmwareConfiguration) {
        let crlf = configuration.content.contains("\r\n");
        let text = match crlf {
            true => Arc::from(configuration.content.replace("\r\n", "\n")),
            false => Arc::from(configuration.content.as_str()),
        };
        self.text = Some((text, crlf));
        self.configuration = Some(configuration);
    }

    /// The read or write under way: its task has not ended (a task that stopped unexpectedly
    /// has ended too).
    pub fn pending_op(&self, tasks: &VecDeque<TaskRecord>) -> Option<&ConfigurationOp> {
        let (task, op) = self.pending.as_ref()?;
        let ended = tasks.iter().any(|record| record.id == *task && record.status != TaskStatus::Running);
        (!ended).then_some(op)
    }

    /// A read is under way.
    pub fn reading(&self, tasks: &VecDeque<TaskRecord>) -> bool {
        matches!(self.pending_op(tasks), Some(ConfigurationOp::Read))
    }

    /// A write is under way.
    pub fn writing(&self, tasks: &VecDeque<TaskRecord>) -> bool {
        matches!(self.pending_op(tasks), Some(ConfigurationOp::Write(_)))
    }

    /// `op` started as `task`: what the last read or write said is cleared.
    pub(crate) fn start(&mut self, task: TaskId, op: ConfigurationOp) {
        self.pending = Some((task, op));
        self.saved = None;
        self.error = None;
    }

    /// `task` ended: what it was, when it is still the pending one (None when a later read or
    /// write took its place).
    pub(crate) fn end(&mut self, task: TaskId) -> Option<ConfigurationOp> {
        match &self.pending {
            Some((pending, _)) if *pending == task => self.pending.take().map(|(_, op)| op),
            _ => None,
        }
    }
}
