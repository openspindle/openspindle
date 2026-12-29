//! The 3D view's point markers: a dot with a white rim, and the ring around a
//! picked, hovered or snapped one, painted over the view. Their parts are shares of the marker's
//! radius.

use egui::{Color32, Painter, Pos2, Stroke};

/// A dot's fill inside its rim (`edge(0.6)`).
const DOT_FILL: f32 = 0.6;
/// A ring's white annulus, from [`DOT_FILL`] to the edge: its middle and its width.
const RING_MIDDLE: f32 = 0.8;
const RING_WIDTH: f32 = 0.4;
/// The band of its colour inside the ring (`edge(0.68)` to `edge(0.88)`).
const BAND_MIDDLE: f32 = 0.78;
const BAND_WIDTH: f32 = 0.2;
/// The markers' sizes, points.
pub mod marker_size {
    /// A dot's diameter on the item being moved, on something else, and on one of the device's
    /// anchors.
    pub const OWN: f32 = 11.0;
    pub const TARGET: f32 = 8.0;
    pub const ANCHOR: f32 = 10.0;
    /// The ring's diameter around a picked, hovered or snapped point.
    pub const RING: f32 = 22.0;
}

/// A dot with a white rim, so it reads on the light metal bed and the dark MDF alike.
pub fn marker_dot(painter: &Painter, centre: Pos2, radius: f32, fill: Color32, rim: Color32) {
    painter.circle_filled(centre, radius, rim);
    painter.circle_filled(centre, radius * DOT_FILL, fill);
}

/// A ring around a picked, hovered or snapped point: white, with a band of its colour.
pub fn marker_ring(painter: &Painter, centre: Pos2, radius: f32, colour: Color32, rim: Color32) {
    painter.circle_stroke(centre, radius * RING_MIDDLE, Stroke::new(radius * RING_WIDTH, rim));
    painter.circle_stroke(centre, radius * BAND_MIDDLE, Stroke::new(radius * BAND_WIDTH, colour));
}
