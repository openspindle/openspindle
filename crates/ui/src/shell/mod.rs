//! The window's frame around the pages: the header, the dialog host, the notices, the shortcuts,
//! file drops and the side panels.

pub mod approvals;
pub mod dialogs;
pub mod drop;
pub mod header;
pub mod notices;
pub mod panels;
pub mod shortcuts;

use crate::theme::space;

/// How far a floating card under the header (approval requests, help) sits from the window's
/// edge, and from the header and the card beside it.
pub const FLOATING_INSET: f32 = space::S4;
pub const FLOATING_GAP: f32 = space::S2;
