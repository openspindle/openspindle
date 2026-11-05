//! System notifications: machine and job transitions, permission reported by the window, and
//! the user's route to macOS settings. Opening an alert navigates; it never commands the machine.

use super::*;
use crate::NotificationPermission;
use openspindle_ports::host::{NotificationAnswer, Notifications, SystemNotification};
use openspindle_ports::{JobPhase, JobState, MachineState, NotificationReason, WaitReason};

/// The notification settings for the packaged app. The root allows this exact system URL.
pub const NOTIFICATION_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.notifications?id=com.openspindle.desktop";

/// Machine alerts have only Open; Fusion sends also offer Not Now. The root uses this namespace
/// to choose the system category without changing the notification port.
pub const MACHINE_NOTIFICATION_PREFIX: &str = "org.openspindle.machine.";
const JOB_PREFIX: &str = "org.openspindle.machine.job.";
const ALARM_PREFIX: &str = "org.openspindle.machine.alarm.";

/// What this app has already announced. Disconnecting preserves it: a reconnect to the same
/// machine must not repeat an outstanding pause or alarm, or an old completed job.
#[derive(Default)]
pub(super) struct MachineNotifications {
    machine: Option<String>,
    job: Option<(String, JobPhase)>,
    completed: Option<String>,
    paused: Option<String>,
    alarm: Option<String>,
}

impl MachineNotifications {
    pub(super) fn new(snapshot: &MachineSnapshot) -> Self {
        let machine = machine_key(snapshot);
        let job = snapshot.job.as_ref().filter(|_| machine.is_some()).map(|job| (job.id.clone(), job.phase));
        Self { machine, job, ..Self::default() }
    }

    fn follow_alarm(&mut self, snapshot: &MachineSnapshot, notifications: &dyn Notifications) {
        let Some(telemetry) = &snapshot.telemetry else { return };
        if !telemetry.is_fresh(unix_ms() as f64) {
            return;
        }
        let emergency = telemetry.estop == Some(true);
        if telemetry.state != MachineState::Alarm && !emergency {
            replace(notifications, &mut self.alarm, None);
            return;
        }
        // One alert for the whole alarm episode, even if later reports fill in its code.
        if self.alarm.is_some() {
            return;
        }
        let Some(device) = &snapshot.connection.device else { return };
        let title = match emergency {
            true => "Emergency stop",
            false => "Machine alarm",
        };
        let body = match (emergency, telemetry.alarm_code()) {
            (true, _) => format!("The emergency stop is active on {}.", device.name),
            (false, Some(code)) => format!("{} reports alarm {code}. Check the machine.", device.name),
            (false, None) => format!("{} is in alarm. Check the machine.", device.name),
        };
        replace(
            notifications,
            &mut self.alarm,
            Some(SystemNotification {
                id: format!("{ALARM_PREFIX}{}:{}", device.host, device.port),
                title: title.to_owned(),
                body,
            }),
        );
    }

    fn follow_job(&mut self, snapshot: &MachineSnapshot, notifications: &dyn Notifications) {
        let Some(job) = &snapshot.job else {
            replace(notifications, &mut self.completed, None);
            replace(notifications, &mut self.paused, None);
            self.job = None;
            return;
        };
        let previous = self.job.as_ref().filter(|(id, _)| *id == job.id).map(|(_, phase)| *phase);
        if previous.is_none() || job.phase != JobPhase::Completed {
            replace(notifications, &mut self.completed, None);
        }
        // Only the controller's verified Completed ends successfully, including its finishing
        // and cleaning stages. Seeing a terminal job for the first time is not a completion.
        if job.phase == JobPhase::Completed && previous.is_some_and(|phase| !phase.is_terminal()) {
            replace(
                notifications,
                &mut self.completed,
                Some(SystemNotification {
                    id: format!("{JOB_PREFIX}{}.completed", job.id),
                    title: "Job completed".to_owned(),
                    body: format!("{} has finished.", job.name),
                }),
            );
        }
        let pause = match self.alarm.is_none() {
            true => pause_notification(snapshot, job),
            false => None,
        };
        replace(notifications, &mut self.paused, pause);
        self.job = Some((job.id.clone(), job.phase));
    }
}

impl Area for MachineNotifications {
    fn follow(&mut self, cx: &mut Cx) -> bool {
        let snapshot = &cx.state.machine.snapshot;
        let Some(machine) = machine_key(snapshot) else { return false };
        let notifications = cx.services.notifications.as_ref();
        if self.machine.as_ref() != Some(&machine) {
            replace(notifications, &mut self.completed, None);
            replace(notifications, &mut self.paused, None);
            replace(notifications, &mut self.alarm, None);
            self.job = None;
            self.machine = Some(machine);
        }
        self.follow_alarm(snapshot, notifications);
        self.follow_job(snapshot, notifications);
        false
    }
}

fn machine_key(snapshot: &MachineSnapshot) -> Option<String> {
    if !snapshot.is_connected() {
        return None;
    }
    let device = snapshot.connection.device.as_ref()?;
    Some(format!("{}:{}:{}", device.host, device.port, device.machine_id()))
}

fn pause_notification(snapshot: &MachineSnapshot, job: &JobState) -> Option<SystemNotification> {
    if job.phase != JobPhase::Paused {
        return None;
    }
    let wait = job.wait.as_ref()?;
    let body = match wait.reason {
        WaitReason::ToolChange if !snapshot.features.is_some_and(|features| features.atc) => {
            match wait.requested_tool {
                Some(tool) => format!("{} is waiting for a manual tool change to T{tool}.", job.name),
                None => format!("{} is waiting for a manual tool change.", job.name),
            }
        }
        // This includes Stop Before and height-map reviews, which the compiler writes as
        // program pauses. A requested feed hold and an automatic tool change need no alert.
        WaitReason::ProgramPause => format!("{} is paused and needs your attention.", job.name),
        _ => return None,
    };
    Some(SystemNotification {
        id: format!(
            "{JOB_PREFIX}{}.pause.{:?}.{:?}.{:016x}",
            job.id,
            wait.reason,
            wait.line,
            wait.since.to_bits()
        ),
        title: "Job needs attention".to_owned(),
        body,
    })
}

/// Replace an outstanding alert only when the situation changes; identical snapshots stay quiet.
fn replace(
    notifications: &dyn Notifications,
    current: &mut Option<String>,
    next: Option<SystemNotification>,
) {
    if current.as_deref() == next.as_ref().map(|notification| notification.id.as_str()) {
        return;
    }
    if let Some(id) = current.take() {
        notifications.withdraw(&id);
    }
    if let Some(notification) = next {
        *current = Some(notification.id.clone());
        log::info!("{}: {}", notification.title, notification.body);
        notifications.notify(notification);
    }
}

impl Core {
    /// Machine notification clicks only show the current Job or Device page. A dismiss leaves
    /// the job and its prompts untouched; subsequent snapshots do not repeat that same alert.
    pub(super) fn machine_notification_answered(&mut self, id: &str, answer: NotificationAnswer) -> bool {
        let page = match id {
            id if id.starts_with(JOB_PREFIX) => Page::Job,
            id if id.starts_with(ALARM_PREFIX) => Page::Device,
            _ => return false,
        };
        self.services.notifications.withdraw(id);
        if answer == NotificationAnswer::Open {
            if page == Page::Job {
                self.state.job.detached_from = None;
                self.state.job.prompt_dismissed = None;
            }
            self.show_page(page);
            self.state.shell.attention += 1;
            self.bump();
        }
        true
    }

    /// The root reports permission at launch and when the app regains focus. A denied or failed
    /// request stays visible until dismissed; enabling notifications removes its notice.
    pub fn set_notification_permission(&mut self, permission: NotificationPermission) {
        if self.state.prefs.notifications == permission {
            return;
        }
        self.state.prefs.notifications = permission;
        self.state.notices.retain(|notice| {
            !matches!(
                notice.message,
                Reason::Notification(
                    NotificationReason::Disabled
                        | NotificationReason::AlertsDisabled
                        | NotificationReason::PermissionFailed
                )
            )
        });
        let problem = match permission {
            NotificationPermission::Disabled => Some((NoticeLevel::Warning, NotificationReason::Disabled)),
            NotificationPermission::AlertsDisabled => {
                Some((NoticeLevel::Warning, NotificationReason::AlertsDisabled))
            }
            NotificationPermission::Failed => {
                Some((NoticeLevel::Error, NotificationReason::PermissionFailed))
            }
            _ => None,
        };
        if let Some((level, reason)) = problem {
            self.notice_with(level, reason, |notice| {
                notice.expires_after = None;
                notice.action = Some(Command::Shell(ShellCmd::OpenNotificationSettings));
            });
        }
        self.bump();
    }

    pub(super) fn open_notification_settings(&mut self) {
        let dialogs = self.services.dialogs.clone();
        let inbox = self.inbox.clone();
        let task = self.new_task("Open Notification Settings");
        self.spawn(async move {
            let result = dialogs.open_url(NOTIFICATION_SETTINGS_URL.to_owned()).await;
            inbox
                .post(Event::Done(Box::new(move |core| match result {
                    Ok(()) => core.finish_task(task, TaskStatus::Succeeded),
                    Err(error) => {
                        let error = error.to_string();
                        log::warn!("Notification settings could not open: {error}");
                        core.finish_task(task, TaskStatus::Failed(error.clone().into()));
                        core.notice(NoticeLevel::Error, NotificationReason::SettingsNotOpened { error });
                    }
                })))
                .await;
        });
    }
}
