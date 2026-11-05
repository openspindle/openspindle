//! The preferences besides those the shell and the views hold (theme, panels, rapids), the
//! diagnostics settings, and the device the app connected to last.

use openspindle_ports::host::Diagnostics;
use openspindle_ports::{ConnectTarget, Reason, UiPrefs};

/// The window's notification permission, read from the operating system, never persisted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationPermission {
    #[default]
    Unavailable,
    NotBundled,
    Requesting,
    Enabled,
    Disabled,
    AlertsDisabled,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct PrefsView {
    /// The stored preferences; its theme, panel widths and rapids are the shell's and the
    /// views' copies.
    pub prefs: UiPrefs,
    pub diagnostics: Diagnostics,
    /// Errors can be reported at all (the build has somewhere to send them).
    pub reporting: bool,
    /// Why the last change to the diagnostics settings was not kept.
    pub diagnostics_error: Option<Reason>,
    pub notifications: NotificationPermission,
    /// The device the app connected to last, as read at launch or remembered since.
    pub last_device: Option<ConnectTarget>,
    /// The launch's one attempt to connect to the last device has started.
    pub reconnect_started: bool,
}
