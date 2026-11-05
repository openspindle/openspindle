//! The height map (P10): the Device row and the Height Map dialog. The map shown is the one the project keeps for
//! the connected device, else for the selected setup's device.

use std::sync::Arc;

use openspindle_app::{AppState, Command, Dialog, MachineCmd, ShellCmd};
use openspindle_ports::{AvailabilityKey, HeightMap, MachineCommand, Outline, StoredHeightMap};

use super::height_grid::height_grid;
use super::reason_words::reason_text;
use super::{action, card_header, close, machine, shell};
use crate::vm::{ActionVm, EmptyVm, HeightMapDialogVm, HeightMapGridVm, HeightMapVm, ReadingVm};

pub(super) fn vm(state: &AppState) -> HeightMapVm {
    let map = stored(state).map(|stored| &stored.map);
    let mut open = action(state, "Open", shell(ShellCmd::OpenDialog(Dialog::HeightMap)));
    if reads_on_open(state) {
        open = open.then(Command::Machine(MachineCmd::ReadHeightMap));
    }
    let header = card_header("Height Map").with_action(open);
    let header = match map {
        Some(map) => header.with_description(format!(
            "{} × {} points · {}",
            map.columns,
            map.rows,
            crate::format::time_of_day(map.received_at)
        )),
        None => header,
    };
    HeightMapVm { header }
}

/// The shown map's grid, made again only when the outline or the device changes: a map may have
/// thousands of cells.
#[derive(Default)]
pub(super) struct GridMemo {
    outline: Option<Arc<Outline>>,
    device: Option<String>,
    grid: Option<Arc<HeightMapGridVm>>,
}

impl GridMemo {
    fn get(&mut self, state: &AppState, stored: Option<&StoredHeightMap>) -> Option<Arc<HeightMapGridVm>> {
        let outline = &state.workspace.outline;
        let device = stored.map(|stored| &stored.device_id);
        let same = self.outline.as_ref().is_some_and(|memo| Arc::ptr_eq(memo, outline))
            && self.device.as_ref() == device;
        if !same {
            self.outline = Some(Arc::clone(outline));
            self.device = device.cloned();
            self.grid = stored.map(|stored| Arc::new(grid(&stored.map)));
        }
        self.grid.clone()
    }
}

pub(super) fn dialog(state: &AppState, memo: &mut GridMemo) -> HeightMapDialogVm {
    let snapshot = &state.machine.snapshot;
    let read = snapshot.availability_of(AvailabilityKey::ReadHeightMap);
    let stored = stored(state);
    HeightMapDialogVm {
        title: "Height Map",
        key: stored.map_or_else(|| device_id(state).unwrap_or_default(), |stored| stored.device_id.clone()),
        clear: clear(state),
        retrieve: retrieve(state),
        compensation: snapshot.telemetry.as_ref().map(|telemetry| {
            let state = match telemetry.compensation {
                Some(_) => "On",
                None => "Off",
            };
            fact("Compensation", state.to_owned())
        }),
        error: state.height_map.error.clone(),
        map: match memo.get(state, stored) {
            Some(grid) => Ok(grid),
            None => Err(EmptyVm::new(match (read.allowed, &read.reason) {
                (false, Some(reason)) => reason_text(reason),
                _ => "No height map retrieved.".to_owned(),
            })),
        },
        close: close(state),
    }
}

/// The device whose map shows: the connected one, else the selected setup's (`machineId`).
fn device_id(state: &AppState) -> Option<String> {
    match &state.machine.snapshot.connection.device {
        Some(device) => Some(format!("{}:{}", device.model, device.name)),
        None => state.workspace.outline.selected_setup().and_then(|plate| plate.assembly.device_id.clone()),
    }
}

fn stored(state: &AppState) -> Option<&StoredHeightMap> {
    let id = device_id(state)?;
    state.workspace.outline.height_maps.iter().find(|stored| stored.device_id == id)
}

/// While the machine applies a map and it can be read now, opening the dialog reads it.
fn reads_on_open(state: &AppState) -> bool {
    let snapshot = &state.machine.snapshot;
    let read = snapshot.availability_of(AvailabilityKey::ReadHeightMap);
    let applying = snapshot.telemetry.as_ref().is_some_and(|telemetry| telemetry.compensation.is_some());
    applying && read.allowed && !read.deferred && state.height_map.reading.is_none()
}

fn clear(state: &AppState) -> ActionVm {
    action(state, "Clear Height Map", machine(MachineCommand::ClearHeightMap))
}

fn retrieve(state: &AppState) -> ActionVm {
    let command = Command::Machine(MachineCmd::ReadHeightMap);
    action(state, "Retrieve Height Map", command)
}

fn grid(map: &HeightMap) -> HeightMapGridVm {
    let statistics = statistics(&map.heights);
    let millimetres = |value: Option<f64>, format: fn(f64) -> String| match value {
        Some(value) => format!("{} mm", format(value)),
        None => String::new(),
    };
    let axes = map.x_coordinates.as_deref().zip(map.y_coordinates.as_deref());
    HeightMapGridVm {
        grid: fact("Grid", format!("{} × {}", map.columns, map.rows)),
        minimum: fact("Minimum", millimetres(statistics.map(|s| s.min), crate::format::height)),
        maximum: fact("Maximum", millimetres(statistics.map(|s| s.max), crate::format::height)),
        range: fact("Range", millimetres(statistics.map(|s| s.max - s.min), crate::format::height_span)),
        heights: height_grid(&map.heights, axes, map.columns, map.rows, false, &[]),
    }
}

fn fact(label: &'static str, value: String) -> ReadingVm {
    ReadingVm::new(label, value, "")
}

#[derive(Clone, Copy)]
struct Statistics {
    count: usize,
    min: f64,
    max: f64,
}

/// The measured heights' count and extremes; None when nothing was measured
/// (`heightStatistics`).
fn statistics(heights: &[Vec<Option<f64>>]) -> Option<Statistics> {
    let mut measured = heights.iter().flatten().filter_map(|height| *height);
    let first = measured.next()?;
    Some(measured.fold(Statistics { count: 1, min: first, max: first }, |s, height| Statistics {
        count: s.count + 1,
        min: s.min.min(height),
        max: s.max.max(height),
    }))
}
