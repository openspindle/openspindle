//! The Device page's own state: the command error dismissed, the
//! last command's error, the work light's inactivity timer, and the Set work offset waiting for its
//! answer.

use super::WorkLightIdle;

use crate::policy::TaskId;

#[derive(Clone, Debug, Default)]
pub struct DeviceView {
    /// The connection error the user dismissed, which shows again only when it changes.
    pub error_dismissed: Option<String>,
    /// The last machine command's error (a command, Reset or Stop), until it is dismissed or
    /// another is sent.
    pub command_error: Option<String>,
    /// The work light's inactivity timer.
    pub work_light: WorkLightIdle,
    /// The Set work offset sent (its task and machine X and Y), whose dialog closes when
    /// it succeeds.
    pub origin_sent: Option<(TaskId, [f64; 2])>,
    /// The device whose profile was last made or tried, so a refusal is not retried each
    /// snapshot; cleared when no device is connected.
    pub profile_tried: Option<String>,
    /// The tool chosen in the tool library to load (its number and library id), which the Tool
    /// card offers besides the setup's.
    pub tool_pick: Option<(i64, String)>,
    /// The jog card's step (mm) and speed (a share of the maximum) the user chose; the card's
    /// defaults while None.
    pub jog_step: Option<f64>,
    pub jog_speed: Option<f64>,
    /// The machine X and Y the Set Work Offset dialog opens with; the machine's work offset while
    /// None.
    pub origin_at: Option<[f64; 2]>,
    /// Keyboard Jogging is on: the arrow keys and Page Up and Page Down jog. Off at every start.
    pub jog_keys: bool,
}
