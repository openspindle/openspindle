//! Why a machine request failed, beside its user-facing message. RPC errors carry
//! it as `data.machine`, so callers can act on a failure without reading its message.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MachineErrorCode {
    /// No verified connection.
    NotConnected,
    /// Another operation holds the machine.
    Busy,
    /// The admission policy refused the request before anything was sent.
    Refused,
    /// The request leaves a running job without the app's Stop: it goes through once it says
    /// the user confirmed it.
    ConfirmationRequired,
    /// The machine answered with an error.
    Rejected,
    /// The machine did not answer in time.
    Timeout,
    /// The command was sent but its effect was not observed.
    Unverified,
    Cancelled,
    ConnectionLost,
    Invalid,
    /// The principal lacks the grant for this request.
    Permission,
}
