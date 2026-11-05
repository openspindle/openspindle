//! Why the system's notifications do not reach the user, or their settings did not open.

use serde::{Deserialize, Serialize};

/// Why the system's notifications do not reach the user, or their settings did not open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "notification", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum NotificationReason {
    /// "Notifications are disabled in macOS."
    Disabled,
    /// "Notification banners are disabled in macOS."
    AlertsDisabled,
    /// "Notification permission could not be requested."
    PermissionFailed,
    /// "Notification settings could not open: …"
    SettingsNotOpened { error: String },
}
