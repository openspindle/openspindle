//! Colours as the screen shows them.

/// A colour in sRGB, 8 bits a channel, with straight (not premultiplied) alpha: the values a
/// theme gives, written to egui's framebuffer as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const WHITE: Self = Self::opaque(255, 255, 255);
    pub const BLACK: Self = Self::opaque(0, 0, 0);
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 255)
    }

    /// `0xRRGGBB`, opaque.
    pub const fn hex(rgb: u32) -> Self {
        Self::opaque((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// The same colour with its alpha scaled by `opacity` (0–1).
    pub fn faded(self, opacity: f32) -> Self {
        self.with_alpha(unit_to_byte(f32::from(self.a) / 255.0 * opacity))
    }

    /// The sRGB-encoded channels as 0–1, alpha last: what goes into a non-sRGB framebuffer.
    pub fn to_srgb_f32(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a].map(|c| f32::from(c) / 255.0)
    }

    /// The channels in linear light, 0–1, alpha as it is.
    pub fn to_linear_f32(self) -> [f32; 4] {
        let [r, g, b, a] = self.to_srgb_f32();
        [decode(r), decode(g), decode(b), a]
    }

    /// From channels in linear light, 0–1, alpha as it is (glTF's base colour factor).
    pub fn from_linear_f32([r, g, b, a]: [f32; 4]) -> Self {
        Self::new(
            unit_to_byte(encode(r.clamp(0.0, 1.0))),
            unit_to_byte(encode(g.clamp(0.0, 1.0))),
            unit_to_byte(encode(b.clamp(0.0, 1.0))),
            unit_to_byte(a),
        )
    }

    /// `t` of the way from this colour to `other` (0–1), mixed in linear light.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let (a, b) = (self.to_linear_f32(), other.to_linear_f32());
        let mix = |i: usize| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0);
        Self::new(
            unit_to_byte(encode(mix(0))),
            unit_to_byte(encode(mix(1))),
            unit_to_byte(encode(mix(2))),
            unit_to_byte(mix(3)),
        )
    }
}

fn unit_to_byte(v: f32) -> u8 {
    // In range after the clamp, so the cast neither wraps nor truncates.
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn decode(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn encode(l: f32) -> f32 {
    if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
}
