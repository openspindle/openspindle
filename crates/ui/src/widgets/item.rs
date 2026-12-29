//! The size of an item: its padding and the gap between its parts.

use crate::theme::space;

/// The padding at its sides and at its top and bottom.
pub const PADDING: (f32, f32) = (space::S3, space::S2_5);

/// The gap between its media, content and actions.
pub const GAP: f32 = space::S2_5;
