//! How a picture is drawn: the studio's lights, with the palette of its theme.

use openspindle_scene::{KeyLight, LightRig, Look, Palette, VisualStyle};

/// The pictures' lights, a studio's soft three-point set: a large key over the viewer's left
/// shoulder, a softer one from the right and a rim from behind, a bright sky and ground for the
/// faces away from them, and little reflection of the surroundings.
const RIG: LightRig = LightRig {
    keys: [
        KeyLight {
            on: true,
            around: -40.0,
            up: 45.0,
            distance: 3.0,
            width: 1.6,
            height: 1.1,
            intensity: 1.1,
            temperature: 5600.0,
        },
        KeyLight {
            on: true,
            around: 55.0,
            up: 25.0,
            distance: 3.0,
            width: 1.2,
            height: 0.8,
            intensity: 0.6,
            temperature: 6500.0,
        },
        KeyLight {
            on: true,
            around: 170.0,
            up: 55.0,
            distance: 3.0,
            width: 0.8,
            height: 0.5,
            intensity: 0.8,
            temperature: 7000.0,
        },
    ],
    fill_intensity: 0.5,
    fill_specular: 0.05,
    sky: 0.8,
    ground: 0.55,
    environment: 0.3,
    tone_mapping: true,
    exposure: 0.95,
    metal_roughness: 0.1,
    metal_metallic: 0.0,
};

/// How a picture is drawn: in `palette`, without rapids, with its edges, under the studio's lights.
pub fn picture_look(palette: Palette) -> Look {
    Look { palette, show_rapids: false, style: VisualStyle::Edges, rig: RIG, light_outlines: None }
}

/// The looks a picture is drawn in, in the light and the dark theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureLooks {
    pub light: Look,
    pub dark: Look,
}
