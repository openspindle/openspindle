//! Plain render data, the orbit camera and picking: what the viewer draws, without GL.
//!
//! A [`Scene`] is layers of plain data, each behind its own `Arc`: whoever builds it hands back
//! the same `Arc` for a layer that did not change, and the viewer rebuilds only the layers whose
//! `Arc` is new. What changes every frame (the theme's colours, whether rapids show, playback,
//! hover) is not in the scene but in [`Look`] and [`LiveOverlay`].
//!
//! Units are millimetres, Z up.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod camera;
mod live;
mod pick;
mod scene;

pub use camera::{FIT_PADDING, FOV, HALF_HEIGHT, Insets, OrbitCamera, PITCH, Preset, Projection, ZOOM};
pub use glam::{Mat4, Vec2, Vec3};
pub use live::{
    CurrentMove, KeyLight, LightRig, LiveOverlay, LiveTool, Look, Palette, Playback, Touch, VisualStyle,
};
pub use pick::{Hit, HitTarget, Moves, Ray, SurfaceHit, pick, pick_surface, pick_with, segment_distance};
pub use scene::{
    Cone, ConeKind, Finish, Grid, Label, LineStyle, Mark, MarkShape, MoveKind, PathRange, PickId, Scene,
    Segment, Shown, Solid, StandingTool, ToolPart, ToolSolid, Toolpath,
};
