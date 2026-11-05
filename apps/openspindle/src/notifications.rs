//! macOS: the system's notifications (UNUserNotificationCenter) for jobs and alarms, with Open,
//! and sends from Autodesk Fusion, with Open and Not Now. Only in an app bundle: the notification
//! center refuses a process that is not one (it raises), so a build run as a bare executable
//! (`cargo run`) shows none.
//!
//! A module allowed `unsafe` code (the workspace denies it): declaring the center's delegate
//! class and its `init` are unsafe in the binding.
#![allow(unsafe_code)]

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSSet, NSString};
use objc2_user_notifications::{
    UNAlertStyle, UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSetting, UNNotificationSettings,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use openspindle_app::{MACHINE_NOTIFICATION_PREFIX, NotificationPermission, Waker};
use openspindle_ports::host::{NotificationAnswer, NotificationSink, Notifications, SystemNotification};

/// The category a send's notification is of: its Open and Not now.
const CATEGORY: &str = "org.openspindle.send";
const MACHINE_CATEGORY: &str = "org.openspindle.machine";
const OPEN: &str = "open";
const DISMISS: &str = "not-now";
/// What the system calls a click on the notification itself.
const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";

type Sink = Arc<Mutex<Option<NotificationSink>>>;

struct Ivars {
    sink: Sink,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the delegate keeps nothing that is
    // not thread-safe: the system calls it on a queue of its own.
    #[unsafe(super(NSObject))]
    #[name = "OpenSpindleNotificationDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &block2::DynBlock<dyn Fn()>,
        ) {
            let action = response.actionIdentifier().to_string();
            let id = response.notification().request().identifier().to_string();
            let answer = match action.as_str() {
                OPEN | DEFAULT_ACTION => Some(NotificationAnswer::Open),
                DISMISS => Some(NotificationAnswer::Dismiss),
                _ => None,
            };
            if let Some(answer) = answer
                && let Some(sink) =
                    self.ivars().sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref()
            {
                sink(id, answer);
            }
            completion.call(());
        }
    }
);

impl Delegate {
    fn new(sink: Sink) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { sink });
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

/// The system's notifications, where the app runs from its bundle.
pub struct MacNotifications {
    /// The center takes notifications: the app runs from its bundle.
    enabled: bool,
    sink: Sink,
    permission: Arc<PermissionState>,
}

struct PermissionState {
    value: Mutex<NotificationPermission>,
    wake: Waker,
}

impl PermissionState {
    fn set(&self, permission: NotificationPermission) {
        let mut value = self.value.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *value == permission {
            return;
        }
        *value = permission;
        drop(value);
        (self.wake)();
    }
}

impl MacNotifications {
    /// Sets the center up once: categories for machine alerts and Fusion sends, the delegate the
    /// answers come to (kept for the app's life: the center holds it weakly), and asking the user
    /// to allow alerts, which the system asks only the first time.
    pub fn new(wake: Waker) -> Self {
        let sink: Sink = Arc::new(Mutex::new(None));
        let enabled = bundled();
        let permission =
            Arc::new(PermissionState { value: Mutex::new(NotificationPermission::Requesting), wake });
        if !enabled {
            log::info!("Notifications off: the app does not run from its bundle");
            permission.set(NotificationPermission::NotBundled);
            return Self { enabled, sink, permission };
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let open = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str(OPEN),
            &NSString::from_str("Open"),
            UNNotificationActionOptions::Foreground,
        );
        let dismiss = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str(DISMISS),
            &NSString::from_str("Not now"),
            UNNotificationActionOptions::empty(),
        );
        let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
            &NSString::from_str(CATEGORY),
            &NSArray::from_retained_slice(&[open.clone(), dismiss]),
            &NSArray::new(),
            UNNotificationCategoryOptions::empty(),
        );
        let machine_category =
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &NSString::from_str(MACHINE_CATEGORY),
                &NSArray::from_retained_slice(&[open]),
                &NSArray::new(),
                UNNotificationCategoryOptions::empty(),
            );
        center.setNotificationCategories(&NSSet::from_retained_slice(&[category, machine_category]));
        let delegate = Delegate::new(Arc::clone(&sink));
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        std::mem::forget(delegate);
        let asked_permission = Arc::clone(&permission);
        let asked = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            // SAFETY: the system owns this nullable error for the duration of the callback.
            if let Some(error) = unsafe { error.as_ref() } {
                log_error("Notification authorization failed", error);
                asked_permission.set(NotificationPermission::Failed);
                return;
            }
            log::info!("Notifications {}", if granted.as_bool() { "allowed" } else { "not allowed" });
            refresh_permission(&asked_permission);
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &asked,
        );
        Self { enabled, sink, permission }
    }

    pub fn permission(&self) -> NotificationPermission {
        *self.permission.value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Re-read settings when the app comes forward, including after a change in System Settings.
    pub fn refresh(&self) {
        if self.enabled {
            refresh_permission(&self.permission);
        }
    }
}

fn refresh_permission(permission: &Arc<PermissionState>) {
    let permission = Arc::clone(permission);
    let read = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the system supplies a non-null settings object for the duration of this callback.
        let settings = unsafe { settings.as_ref() };
        let status = match settings.authorizationStatus() {
            UNAuthorizationStatus::Denied => NotificationPermission::Disabled,
            UNAuthorizationStatus::Authorized | UNAuthorizationStatus::Provisional => {
                match settings.alertSetting() == UNNotificationSetting::Enabled
                    && settings.alertStyle() != UNAlertStyle::None
                {
                    true => NotificationPermission::Enabled,
                    false => NotificationPermission::AlertsDisabled,
                }
            }
            // An unanswered request, or one that failed, keeps its current state.
            _ => return,
        };
        permission.set(status);
    });
    UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&read);
}

fn log_error(action: &str, error: &NSError) {
    log::warn!(
        "{action}: {} (domain: {}, code: {})",
        error.localizedDescription(),
        error.domain(),
        error.code()
    );
}

/// Whether the app runs from its bundle (OpenSpindle.app), which the notification center needs.
fn bundled() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}

impl Notifications for MacNotifications {
    fn listen(&self, sink: NotificationSink) {
        *self.sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(sink);
    }

    fn notify(&self, notification: SystemNotification) {
        if !self.enabled {
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notification.title));
        content.setBody(&NSString::from_str(&notification.body));
        let category = match notification.id.starts_with(MACHINE_NOTIFICATION_PREFIX) {
            true => MACHINE_CATEGORY,
            false => CATEGORY,
        };
        content.setCategoryIdentifier(&NSString::from_str(category));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&notification.id),
            &content,
            None,
        );
        let permission = Arc::clone(&self.permission);
        let id = notification.id;
        let submitted = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: the system owns this nullable error for the duration of the callback.
            if let Some(error) = unsafe { error.as_ref() } {
                log_error(&format!("Notification {id} could not be scheduled"), error);
                refresh_permission(&permission);
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&submitted));
    }

    fn withdraw(&self, id: &str) {
        if !self.enabled {
            return;
        }
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }
}
