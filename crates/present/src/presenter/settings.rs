//! The Settings dialog: General (appearance, log level, the simulator), PCB, and Privacy where
//! errors can be reported. Changes apply at once.

use openspindle_app::{AppState, NotificationPermission, ShellCmd};
use openspindle_ports::ThemeMode;
use openspindle_ports::host::{DiagnosticsPatch, LogLevel};

use super::{action, close, pcb, shell, simulator};
use crate::IconId;
use crate::vm::{
    FieldKindVm, FieldVm, GeneralSettingsVm, NotificationSettingsVm, PrivacySettingsVm, SelectFieldVm,
    SettingsPage, SettingsPageVm, SettingsVm, Severity, StatusLineVm, ToggleVm,
};

pub(super) fn dialog(state: &AppState) -> SettingsVm {
    let page = |page: SettingsPage, label: &'static str, icon: IconId| SettingsPageVm { page, label, icon };
    let mut pages = vec![
        page(SettingsPage::General, "General", IconId::SlidersHorizontal),
        page(SettingsPage::Pcb, "PCB", IconId::CircuitBoard),
    ];
    if state.prefs.reporting {
        pages.push(page(SettingsPage::Privacy, "Privacy", IconId::Lock));
    }
    SettingsVm {
        title: "Settings",
        pages,
        general: general(state),
        privacy: privacy(state),
        simulator: simulator::settings(state),
        pcb: pcb::settings(state),
        close: close(state),
    }
}

fn general(state: &AppState) -> GeneralSettingsVm {
    let theme = |theme: ThemeMode, label: &str| {
        (state.shell.theme == theme, action(state, label, shell(ShellCmd::SetTheme(theme))))
    };
    let level = |level: LogLevel, label: &str| {
        let patch = DiagnosticsPatch { log_level: Some(level), ..DiagnosticsPatch::default() };
        let chosen = state.prefs.diagnostics.log_level == level;
        (chosen, action(state, label, shell(ShellCmd::SetDiagnostics(patch))))
    };
    GeneralSettingsVm {
        appearance: FieldVm::new(FieldKindVm::Select(SelectFieldVm::marked(
            "Appearance",
            vec![
                theme(ThemeMode::System, "System"),
                theme(ThemeMode::Light, "Light"),
                theme(ThemeMode::Dark, "Dark"),
            ],
        ))),
        log_level: FieldVm::new(FieldKindVm::Select(SelectFieldVm::marked(
            "Log Level",
            vec![
                level(LogLevel::Error, "Error"),
                level(LogLevel::Warning, "Warning"),
                level(LogLevel::Info, "Info"),
                level(LogLevel::Debug, "Debug"),
                level(LogLevel::Trace, "Trace"),
            ],
        ))),
        notifications: notifications(state),
        error: state.prefs.diagnostics_error.as_ref().map(super::reason_words::reason_text),
    }
}

fn notifications(state: &AppState) -> Option<NotificationSettingsVm> {
    let (severity, text) = match state.prefs.notifications {
        NotificationPermission::Unavailable => return None,
        NotificationPermission::NotBundled => (Severity::Info, "Available in the installed app"),
        NotificationPermission::Requesting => (Severity::Info, "Waiting for permission…"),
        NotificationPermission::Enabled => (Severity::Success, "Enabled"),
        NotificationPermission::Disabled => (Severity::Warning, "Disabled in macOS"),
        NotificationPermission::AlertsDisabled => (Severity::Warning, "Banners disabled in macOS"),
        NotificationPermission::Failed => (Severity::Error, "Permission request failed"),
    };
    let open = match state.prefs.notifications {
        NotificationPermission::Disabled
        | NotificationPermission::AlertsDisabled
        | NotificationPermission::Failed
        | NotificationPermission::Enabled => {
            Some(action(state, "Open Notification Settings", shell(ShellCmd::OpenNotificationSettings)))
        }
        _ => None,
    };
    Some(NotificationSettingsVm {
        label: "Notifications",
        hint: "macOS notifications for completed jobs, pauses needing attention, machine alarms, and sends from Autodesk Fusion.",
        status: StatusLineVm::new(severity, text),
        open,
    })
}

fn privacy(state: &AppState) -> Option<PrivacySettingsVm> {
    if !state.prefs.reporting {
        return None;
    }
    let settings = state.prefs.diagnostics;
    let report = "Send Error Reports Automatically";
    let flip = DiagnosticsPatch {
        report_automatically: Some(!settings.report_automatically),
        ..DiagnosticsPatch::default()
    };
    Some(PrivacySettingsVm {
        report_automatically: ToggleVm {
            hint: Some(
                "Errors are sent with the app version and your system, never your projects.".to_owned(),
            ),
            label: report.into(),
            on: Some(settings.report_automatically),
            action: action(state, report, shell(ShellCmd::SetDiagnostics(flip))),
        },
        error: state.prefs.diagnostics_error.as_ref().map(super::reason_words::reason_text),
    })
}
