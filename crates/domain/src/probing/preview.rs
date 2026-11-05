//! Where NC probes, as previews show it: planned grids and touch-offs, never
//! measured heights.
//!
//! The caller keeps the result, as reading is linear in the program.

use serde::{Deserialize, Serialize};

use crate::geometry::frame::{Vec2, XY};
use crate::machines::catalog::definition_of_assembly;
use crate::models::composition::{Assembly, ModelSource};
use crate::setup::machine::machine_to_table;
use openspindle_nc::gcode::GCodeProgram;

use super::strategy::MachineProbing;

/// The frames previews place probing in: relative to where the probe starts, as NC places it
/// until it moves the probe in machine coordinates; the machine's own (G53); and the bed's, where
/// registration puts the machine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewFrame {
    Machine,
    Bed,
    Probe,
}

/// Where the probe is, in one of the preview frames, marked with it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProbeAt {
    pub frame: PreviewFrame,
    pub at: XY,
}

/// Where the probe starts, before NC moves it in machine coordinates: its own frame's origin.
pub const PROBE_START: ProbeAt = ProbeAt { frame: PreviewFrame::Probe, at: [0.0, 0.0] };

/// A planned rectangular probe grid, in one of the preview frames: XY samples only, never
/// measured heights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeGrid {
    /// One-based line of the probing block in its NC source.
    pub source_line: usize,
    pub frame: PreviewFrame,
    /// Its first sample.
    pub start: XY,
    /// Its extent from the start, negative along an axis it runs back on.
    pub size: Vec2,
    /// Its samples along each axis, both edges included.
    pub points: Vec2,
    /// In the order the probe visits them.
    pub samples: Vec<XY>,
    /// How high above its first touch the probe moves between samples (the firmware's H); None
    /// when the NC leaves it to the firmware.
    pub clearance: Option<f64>,
}

/// A planned touch-off, in one of the preview frames: where the probe touches the stock top,
/// never a measured height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeTouch {
    pub frame: PreviewFrame,
    pub at: XY,
    /// One-based line of its first touch in its NC source.
    pub source_line: usize,
}

/// The grids a program probes and how many samples they have in all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbingPreview {
    pub grids: Vec<ProbeGrid>,
    pub point_count: usize,
}

/// The grids a program probes, as the machine's firmware reads its NC (`readers.grids`): planned
/// XY samples only, never measured heights. Nothing for a machine that does not probe.
pub fn get_probing_preview(program: &GCodeProgram, probing: Option<&MachineProbing>) -> ProbingPreview {
    let Some(probing) = probing else { return ProbingPreview::default() };
    let grids = (probing.readers.grids)(program);
    let point_count = grids.iter().map(|grid| grid.samples.len()).sum();
    ProbingPreview { grids, point_count }
}

/// Where a program's touch-offs touch, as the machine's firmware reads its NC
/// (`readers.touches`): planned XY only, never measured heights. Nothing for a machine that does
/// not probe.
pub fn get_probe_touches(program: &GCodeProgram, probing: Option<&MachineProbing>) -> Vec<ProbeTouch> {
    let Some(probing) = probing else { return vec![] };
    let preview = get_probing_preview(program, Some(probing));
    (probing.readers.touches)(program, &preview.grids)
}

/// A touch-off's machine XY on the setup's table, as the viewer places it; None on a machine no machine definition
/// has.
pub fn register_probe_touch(
    touch: &ProbeTouch,
    setup: &Assembly,
    models: &dyn ModelSource,
) -> Option<ProbeTouch> {
    if touch.frame != PreviewFrame::Machine {
        return Some(*touch);
    }
    definition_of_assembly(setup, models)?;
    Some(ProbeTouch { frame: PreviewFrame::Bed, at: machine_to_table(setup, models)(touch.at), ..*touch })
}

/// A grid's machine XY on the setup's table, as the viewer places it; None on a machine no machine definition has.
pub fn register_probe_grid(
    grid: &ProbeGrid,
    setup: &Assembly,
    models: &dyn ModelSource,
) -> Option<ProbeGrid> {
    if grid.frame != PreviewFrame::Machine {
        return Some(grid.clone());
    }
    definition_of_assembly(setup, models)?;
    let to_table = machine_to_table(setup, models);
    Some(ProbeGrid {
        frame: PreviewFrame::Bed,
        start: to_table(grid.start),
        samples: grid.samples.iter().map(|sample| to_table(*sample)).collect(),
        ..grid.clone()
    })
}

/// How far a preview has revealed a grid: its revealed samples and the one probing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridProgress {
    pub revealed_count: usize,
    pub active_point: Option<usize>,
}

/// Preview cursor only: revealed samples are planned steps, never completed measurements.
/// `progress` is a percentage, 100 where the preview does not say.
pub fn probe_grid_progress(
    grid: &ProbeGrid,
    preview_line: Option<f64>,
    preview_probe_point: Option<f64>,
    progress: f64,
) -> GridProgress {
    let count = grid.samples.len();
    if let Some(line) = preview_line {
        let source_line = grid.source_line as f64;
        if !line.is_finite() || line < source_line {
            return GridProgress { revealed_count: 0, active_point: None };
        }
        if line > source_line {
            return GridProgress { revealed_count: count, active_point: None };
        }
        let last = count as f64 - 1.0;
        let active = match preview_probe_point {
            Some(point) if point.is_finite() => point.floor().min(last).max(0.0),
            _ => last,
        };
        // An empty grid's active point is -1, revealing none.
        if active < 0.0 {
            return GridProgress { revealed_count: 0, active_point: None };
        }
        let active = active as usize;
        return GridProgress { revealed_count: active + 1, active_point: Some(active) };
    }
    let progress = if progress.is_finite() { progress } else { 0.0 };
    let revealed = ((count as f64 * progress) / 100.0).ceil().min(count as f64).max(0.0) as usize;
    GridProgress {
        revealed_count: revealed,
        active_point: (revealed > 0 && revealed < count).then(|| revealed - 1),
    }
}
