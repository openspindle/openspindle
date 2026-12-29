//! The height map a machine reports.

use serde::{Deserialize, Serialize};

pub const HEIGHT_MAP_AXIS_SAMPLES: u32 = 255;
pub const HEIGHT_MAP_SAMPLES: u32 = 16_384;
pub const HEIGHT_MAP_RESPONSE_BYTES: usize = 128 * 1024;

/// Relative grid compensation as reported by the machine, never absolute machine Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeightMap {
    pub columns: u32,
    pub rows: u32,
    pub heights: Vec<Vec<Option<f64>>>,
    /// Millimetre offsets from the grid start, in the same order as heights.
    pub x_coordinates: Option<Vec<f64>>,
    pub y_coordinates: Option<Vec<f64>>,
    pub raw: String,
    pub received_at: f64,
    pub device_id: String,
}

impl HeightMap {
    /// `HeightMapSchema`'s checks: its sizes agree, within the limits.
    pub fn is_consistent(&self) -> bool {
        let sizes = (1..=HEIGHT_MAP_AXIS_SAMPLES).contains(&self.columns)
            && (1..=HEIGHT_MAP_AXIS_SAMPLES).contains(&self.rows)
            && self.columns * self.rows <= HEIGHT_MAP_SAMPLES;
        let samples = self.heights.len() == self.rows as usize
            && self.heights.iter().all(|row| row.len() == self.columns as usize)
            && self
                .heights
                .iter()
                .flatten()
                .flatten()
                .all(|height| crate::primitives::is_coordinate(*height));
        let coordinates = self.x_coordinates.as_ref().is_none_or(|x| x.len() == self.columns as usize)
            && self.y_coordinates.as_ref().is_none_or(|y| y.len() == self.rows as usize);
        sizes
            && samples
            && coordinates
            && self.raw.len() <= HEIGHT_MAP_RESPONSE_BYTES
            && self.received_at >= 0.0
            && !self.device_id.is_empty()
            && self.device_id.len() <= 256
    }
}
