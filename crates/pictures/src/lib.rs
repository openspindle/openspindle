//! The pictures the app keeps (`PictureRenderer`): Home's project pictures (a setup's stock,
//! part and toolpath) and the model cards' model pictures, drawn off the window through a viewer
//! of its own on the window's GPU device, read back and kept as PNG, in the light and the dark
//! theme. The app calls it on a blocking thread; it waits for the GPU.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]
// Proving the viewer behind its Mutex is Send and Sync walks wgpu's types deeper than the default
// limit of 128.
#![recursion_limit = "256"]

use std::sync::{Arc, Mutex};

use image::ImageEncoder;
use openspindle_ports::host::Picture;
use openspindle_ports::{Finish, Frame3, HostError, Outline, PictureRenderer, SetupId, ToolpathData};
use openspindle_present::{PICTURE_SCALE, PictureLooks};
use openspindle_scene::{LiveOverlay, Look, OrbitCamera, Scene};
use openspindle_viewer::{Gpu, OffscreenCamera, OffscreenInput, ViewerGpu};

/// A setup's picture's size in points, drawn at [`PICTURE_SCALE`] pixels a point as the
/// strategies' are: wider than any tile, at 16:9.
const SIZE: [f32; 2] = [384.0, 216.0];
/// A model's, at 4:3 as the cards show them: wider than any card's.
const MODEL_SIZE: [f32; 2] = [256.0, 192.0];

/// The window's GPU and the viewer drawing on it, made at the first picture.
pub struct Pictures {
    gpu: Option<Gpu>,
    looks: PictureLooks,
    viewer: Mutex<Option<ViewerGpu>>,
}

impl Pictures {
    /// Pictures on `gpu` (the window's device and the render pass it draws in) in `looks`;
    /// without a GPU, none.
    pub fn new(gpu: Option<Gpu>, looks: PictureLooks) -> Self {
        Self { gpu, looks, viewer: Mutex::new(None) }
    }

    /// `scene` from `camera` at `size` points, in the light and the dark theme, as `stamp`.
    pub fn render(
        &self,
        scene: &Scene,
        camera: OrbitCamera,
        size: [f32; 2],
        stamp: String,
    ) -> Result<Picture, HostError> {
        let Some(Gpu { device, queue, target }) = &self.gpu else {
            return Err(HostError::NotAvailable("There is no GPU to draw pictures with.".to_owned()));
        };
        let mut viewer = self.viewer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if viewer.is_none() {
            *viewer = Some(ViewerGpu::new(device, *target).map_err(failed)?);
        }
        let Some(viewer) = viewer.as_mut() else { return Err(failed("no viewer")) };
        let mut draw = |look: &Look| -> Result<Arc<[u8]>, HostError> {
            let input = OffscreenInput {
                scene,
                camera: OffscreenCamera::Orbit(camera),
                look,
                live: &LiveOverlay::default(),
                size_px: size.map(|points| (points * PICTURE_SCALE) as u32),
                pixels_per_point: PICTURE_SCALE,
            };
            let image = viewer.render_offscreen(device, queue, &input).map_err(failed)?;
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&image.rgba, image.width, image.height, image::ExtendedColorType::Rgba8)
                .map_err(failed)?;
            Ok(png.into())
        };
        let light = draw(&self.looks.light)?;
        let dark = draw(&self.looks.dark)?;
        Ok(Picture { stamp, light, dark: Some(dark) })
    }
}

fn failed(error: impl std::fmt::Display) -> HostError {
    HostError::Format(format!("The picture could not be drawn: {error}"))
}

impl PictureRenderer for Pictures {
    fn setup(
        &self,
        outline: Arc<Outline>,
        plate: SetupId,
        part: Option<Arc<[u8]>>,
        toolpath: Option<Arc<ToolpathData>>,
        stamp: String,
    ) -> Result<Picture, HostError> {
        let Some((scene, camera)) = openspindle_present::setup_picture(
            &outline,
            &plate,
            part.as_deref(),
            toolpath,
            SIZE[0] / SIZE[1],
        ) else {
            return Err(failed("the setup has nothing to draw"));
        };
        self.render(&scene, camera, SIZE, stamp)
    }

    fn model(
        &self,
        parts: Vec<(Arc<[u8]>, Frame3)>,
        finish: Finish,
        own_colours: bool,
        stamp: String,
    ) -> Result<Picture, HostError> {
        let aspect = MODEL_SIZE[0] / MODEL_SIZE[1];
        let Some((scene, camera)) = openspindle_present::model_picture(&parts, &finish, own_colours, aspect)
        else {
            return Err(failed("the model has nothing to draw"));
        };
        self.render(&scene, camera, MODEL_SIZE, stamp)
    }
}
