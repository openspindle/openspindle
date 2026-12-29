//! The system's notifications: one that asks for the user while the window is behind others (a
//! send from Autodesk Fusion), with Open and a dismissing action, and how the user answered it.

/// How the user answered a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationAnswer {
    /// Open, or the notification itself: the app comes forward on what it asks.
    Open,
    /// The dismissing action ("Not now").
    Dismiss,
}

/// A notification, by the id its answer comes back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemNotification {
    pub id: String,
    pub title: String,
    pub body: String,
}

/// Where the answers go: the notification's id and the answer, from any thread.
pub type NotificationSink = Box<dyn Fn(String, NotificationAnswer) + Send + Sync>;

/// The system's notifications. Where the system shows none (a build that is not an app bundle,
/// another system), notifying does nothing and no answer comes.
pub trait Notifications: Send + Sync {
    /// Where the answers go from now on.
    fn listen(&self, sink: NotificationSink);
    fn notify(&self, notification: SystemNotification);
    /// Takes back the notification `id`, answered here or no longer waiting.
    fn withdraw(&self, id: &str);
}

/// No notifications: what stands in where the system shows none.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoNotifications;

impl Notifications for NoNotifications {
    fn listen(&self, _sink: NotificationSink) {}
    fn notify(&self, _notification: SystemNotification) {}
    fn withdraw(&self, _id: &str) {}
}
