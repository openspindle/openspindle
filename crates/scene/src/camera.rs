//! The orbit camera: looking at a target from a direction, Z up, millimetres. A view ±190 mm tall at the target at zoom 1, zoom 0.2–12, from
//! straight down to straight up (the view cube looks from below too). It projects as Fusion's
//! View › Camera offers: orthographic, perspective, or perspective but for the views along an
//! axis. The zoom alone sizes the view at the target in each, so a switch on a face holds still.

use std::ops::RangeInclusive;

use glam::{Mat4, Vec2, Vec3};

/// Half the view's height at zoom 1, millimetres.
pub const HALF_HEIGHT: f32 = 190.0;
pub const ZOOM: RangeInclusive<f32> = 0.2..=12.0;
/// Degrees above the XY plane: from straight up to straight down, short of the poles where the
/// screen's right is undefined.
pub const PITCH: RangeInclusive<f32> = -89.99..=89.99;
/// The fit's margin around what it frames.
pub const FIT_PADDING: f32 = 1.2;
/// How far the eye is from the target at least (only the clipping depends on it).
const MIN_DISTANCE: f32 = 650.0;
/// Perspective's vertical field of view, degrees.
pub const FOV: f32 = 30.0;
/// How far, degrees, a view may turn from looking along an axis and still be on its face.
const ON_FACE: f32 = 1e-3;
/// Perspective's near plane: this share of the eye's distance from the target.
const NEAR_SHARE: f32 = 0.01;

/// How a 3D view projects (Fusion's View › Camera).
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Projection {
    Orthographic,
    Perspective,
    /// Perspective, but orthographic while the view looks along an axis (a face of the cube).
    #[default]
    PerspectiveOrthoFaces,
}

/// The views the toolbar offers.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    Perspective,
    Top,
    Front,
}

impl Preset {
    /// The direction the camera looks from (Front from straight in
    /// front, a face of the view cube), as yaw and pitch.
    fn angles(self) -> (f32, f32) {
        let pitch = |back: f32, up: f32| up.atan2(back).to_degrees();
        match self {
            Self::Perspective => (0.0, pitch(540.0, 430.0)),
            Self::Top => (0.0, *PITCH.end()),
            Self::Front => (0.0, 0.0),
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    pub target: Vec3,
    /// Around Z from the front (−Y), degrees.
    pub yaw: f32,
    /// Above the XY plane, degrees.
    pub pitch: f32,
    /// How far the eye is from the target when orthographic, and how far around it the scene
    /// reaches (the fit sets it from what it frames): the clipping depends on it.
    pub distance: f32,
    pub zoom: f32,
    /// How it projects: in perspective, the eye is where the zoom puts it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub projection: Projection,
}

/// How far in from each side of a view, points, the panels or cards over it reach: the fit frames
/// in what they leave free.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Insets {
    /// Covered `right` points from the right side only.
    pub fn right(right: f32) -> Self {
        Self { right, ..Self::default() }
    }

    /// Whether every side is a finite length, none negative.
    pub fn is_valid(&self) -> bool {
        [self.left, self.top, self.right, self.bottom].iter().all(|side| side.is_finite() && *side >= 0.0)
    }
}

impl Default for OrbitCamera {
    /// At the origin, in the perspective preset, at zoom 1: the app fits it to the scene.
    fn default() -> Self {
        let (yaw, pitch) = Preset::Perspective.angles();
        Self {
            target: Vec3::ZERO,
            yaw,
            pitch,
            distance: MIN_DISTANCE,
            zoom: 1.0,
            projection: Projection::default(),
        }
    }
}

impl OrbitCamera {
    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.eye_distance()
    }

    /// Whether it draws in perspective now: in perspective, or with ortho faces off a face.
    pub fn perspective(&self) -> bool {
        match self.projection {
            Projection::Orthographic => false,
            Projection::Perspective => true,
            Projection::PerspectiveOrthoFaces => !self.on_face(),
        }
    }

    /// Whether it looks along an axis: from the front, back, left, right, top or bottom (top
    /// and bottom at the pitch's limits).
    pub fn on_face(&self) -> bool {
        if self.pitch.abs() >= *PITCH.end() - ON_FACE {
            return true;
        }
        let quarter = self.yaw.rem_euclid(90.0);
        self.pitch.abs() <= ON_FACE && (quarter <= ON_FACE || quarter >= 90.0 - ON_FACE)
    }

    /// How far the eye is from the target: in perspective, where the view at the target is as
    /// tall as the zoom makes it.
    fn eye_distance(&self) -> f32 {
        match self.perspective() {
            true => self.frustum_height() * 0.5 / half_fov_tan(),
            false => self.distance,
        }
    }

    /// How far `point` is in front of the eye, along the view.
    pub fn depth(&self, point: Vec3) -> f32 {
        (point - self.eye()).dot(-self.back())
    }

    /// From the target towards the eye.
    pub fn back(&self) -> Vec3 {
        let (yaw, pitch) = (self.yaw.to_radians(), self.pitch.to_radians());
        Vec3::new(yaw.sin() * pitch.cos(), -yaw.cos() * pitch.cos(), pitch.sin())
    }

    /// The screen's right and up in the world.
    pub fn axes(&self) -> (Vec3, Vec3) {
        let forward = -self.back();
        let right = forward.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
        (right, right.cross(forward).normalize_or(Vec3::Z))
    }

    pub fn set_preset(&mut self, preset: Preset) {
        (self.yaw, self.pitch) = preset.angles();
    }

    /// Turns the view by a drag of `dx`, `dy` points in a view `height` points tall (a drag
    /// across the view's height turns it a full turn).
    pub fn orbit(&mut self, dx: f32, dy: f32, height: f32) {
        let per_point = 360.0 / height.max(1.0);
        self.yaw = (self.yaw - dx * per_point).rem_euclid(360.0);
        self.pitch = (self.pitch + dy * per_point).clamp(*PITCH.start(), *PITCH.end());
    }

    /// Puts the target where the view's centre ray meets `point`'s depth, without changing what
    /// the view shows, so that it turns about what is in the middle of the view: in perspective
    /// the zoom follows the eye's new distance. Nothing changes for a point behind the eye, or
    /// one the zoom cannot reach.
    pub fn recentre(&mut self, point: Vec3) {
        let (eye, back) = (self.eye(), self.back());
        let depth = (point - eye).dot(-back);
        if depth <= f32::EPSILON {
            return;
        }
        if self.perspective() {
            let zoom = self.zoom * self.eye_distance() / depth;
            if !ZOOM.contains(&zoom) {
                return;
            }
            self.zoom = zoom;
        }
        self.target = eye - back * depth;
    }

    /// Moves the target with a drag of `dx`, `dy` points (y down), so the scene at the target's
    /// depth follows the pointer.
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let per_point = self.world_per_point(height);
        let (right, up) = self.axes();
        self.target += (-right * dx + up * dy) * per_point;
    }

    /// Zooms by `factor` (above 1 is closer), keeping `at` (the pointer's offset from the view's
    /// centre in points, y down) over the same point of the scene at the target's depth. In
    /// perspective that moves the eye: a dolly.
    pub fn zoom_by(&mut self, factor: f32, at: Vec2, height: f32) {
        let (right, up) = self.axes();
        let pivot = self.target + (right * at.x - up * at.y) * self.world_per_point(height);
        self.zoom_about(factor, pivot);
    }

    /// Zooms by `factor` (above 1 is closer) about `pivot`, a point of the scene that stays where
    /// it shows: the eye and the target move towards it (or away), never past it. Orthographic,
    /// the target keeps its depth (the eye's distance doesn't change with the zoom there).
    pub fn zoom_about(&mut self, factor: f32, pivot: Vec3) {
        let before = self.zoom;
        self.zoom = (self.zoom * factor).clamp(*ZOOM.start(), *ZOOM.end());
        let shrink = before / self.zoom.max(f32::EPSILON);
        let target = pivot + (self.target - pivot) * shrink;
        let back = self.back();
        self.target = match self.perspective() {
            true => target,
            false => target + back * (self.target - target).dot(back),
        };
    }

    /// Frames a box, keeping the direction: the target goes to its centre and the zoom makes
    /// its projection fit with a margin (fitOrthographicBounds; in perspective, each corner inside
    /// the frustum). `aspect` is width / height.
    pub fn fit(&mut self, min: Vec3, max: Vec3, aspect: f32) {
        let half = (max - min) * 0.5;
        let (right, up) = self.axes();
        let aspect = aspect.max(0.01);
        self.target = (min + max) * 0.5;
        self.distance = (1.6 * (max - min).length()).max(MIN_DISTANCE);
        let zoom = match self.perspective() {
            true => {
                // The eye's distance that puts each corner inside: its side offset over the
                // frustum's slope, past its own depth towards the eye.
                let back = self.back();
                let (tan_y, tan_x) = (half_fov_tan() / FIT_PADDING, half_fov_tan() * aspect / FIT_PADDING);
                let corner = |i: u8| {
                    let pick = |bit: u8, v: f32| if i & bit == 0 { -v } else { v };
                    Vec3::new(pick(1, half.x), pick(2, half.y), pick(4, half.z))
                };
                let distance = (0..8)
                    .map(|i| {
                        let p = corner(i);
                        p.dot(back) + (p.dot(right).abs() / tan_x).max(p.dot(up).abs() / tan_y)
                    })
                    .fold(1.0_f32, f32::max);
                HALF_HEIGHT / (distance * half_fov_tan())
            }
            false => {
                let reach = |axis: Vec3| half.dot(axis.abs());
                let (w, h) = (reach(right).max(1.0) * FIT_PADDING, reach(up).max(1.0) * FIT_PADDING);
                (HALF_HEIGHT / h).min(HALF_HEIGHT * aspect / w)
            }
        };
        self.zoom = zoom.clamp(*ZOOM.start(), *ZOOM.end());
    }

    /// Frames a box, as [`Self::fit`] does, in the part of a view `size` points large that
    /// `covered` leaves free: fitted to that part's shape and size, its centre at that part's.
    /// With too little left free, in the whole view.
    pub fn fit_within(&mut self, min: Vec3, max: Vec3, size: Vec2, covered: Insets) {
        let size = size.max(Vec2::ONE);
        let free = size - Vec2::new(covered.left + covered.right, covered.top + covered.bottom);
        if !covered.is_valid() || free.x < 1.0 || free.y < 1.0 {
            self.fit(min, max, size.x / size.y);
            return;
        }
        self.fit(min, max, free.x / free.y);
        self.zoom = (self.zoom * free.y / size.y).clamp(*ZOOM.start(), *ZOOM.end());
        // From the view's centre to the free part's, y down.
        let offset = Vec2::new(covered.left - covered.right, covered.top - covered.bottom) / 2.0;
        self.pan(offset.x, offset.y, size.y);
    }

    /// The world size of one point at the target's depth in a view `height` points tall.
    pub fn world_per_point(&self, height: f32) -> f32 {
        self.frustum_height() / height.max(1.0)
    }

    /// The world size of one point at `point`'s depth (0 at the eye and behind it).
    pub fn world_per_point_at(&self, point: Vec3, height: f32) -> f32 {
        match self.perspective() {
            true => self.world_per_point(height) * self.depth(point).max(0.0) / self.eye_distance(),
            false => self.world_per_point(height),
        }
    }

    /// The view's height at the target's depth in millimetres.
    pub fn frustum_height(&self) -> f32 {
        2.0 * HALF_HEIGHT / self.zoom.max(f32::EPSILON)
    }

    /// The near and far clipping distances from the eye: in perspective, from a share of the
    /// eye's distance to past the scene's reach behind the target.
    pub fn near_far(&self) -> (f32, f32) {
        match self.perspective() {
            true => {
                let eye = self.eye_distance();
                (eye * NEAR_SHARE, eye + 2.0 * self.distance.max(MIN_DISTANCE))
            }
            false => (0.1, (self.distance * 8.0).max(3000.0)),
        }
    }

    /// World to eye, looking from `eye()` at `target` with Z up (right-handed, as GL).
    pub fn view(&self) -> Mat4 {
        let (_, up) = self.axes();
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, up)
    }

    /// Eye to clip for a view `aspect` (width / height) wide, as GL's `glOrtho` or
    /// `gluPerspective`.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(1e-3);
        let (near, far) = self.near_far();
        if self.perspective() {
            return glam::camera::rh::proj::opengl::perspective(FOV.to_radians(), aspect, near, far);
        }
        let half_h = self.frustum_height() * 0.5;
        let half_w = half_h * aspect;
        glam::camera::rh::proj::opengl::orthographic(-half_w, half_w, -half_h, half_h, near, far)
    }

    /// World to clip for a view `size` points large.
    pub fn view_projection(&self, size: Vec2) -> Mat4 {
        self.projection(size.x / size.y.max(1.0)) * self.view()
    }

    /// Where `point` shows in a view `size` points large, in points from its top left.
    pub fn project(&self, point: Vec3, size: Vec2) -> Vec2 {
        let ndc = self.view_projection(size).project_point3(point);
        Vec2::new((ndc.x + 1.0) * 0.5 * size.x, (1.0 - ndc.y) * 0.5 * size.y)
    }
}

/// The tangent of half the perspective's field of view.
fn half_fov_tan() -> f32 {
    (FOV.to_radians() * 0.5).tan()
}
