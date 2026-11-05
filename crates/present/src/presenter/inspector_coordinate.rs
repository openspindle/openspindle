//! The coordinate inspector: the coordinate selected in a setup's Coordinates, with its name and
//! where it is relative to the setup's WCS and in machine coordinates.

use openspindle_app::AppState;
use openspindle_ports::{CoordinateItem, SetupOutline};

use super::coordinates;
use super::point_panel::PointSubject;
use crate::vm::{PointPanelVm, RowId, XyzRowVm, XyzVm};

/// The point panel of `coordinate` on `setup`; None for one that is gone (a saved position
/// removed, anchors not read).
pub(super) fn vm(
    state: &AppState,
    plate: &SetupOutline,
    coordinate: &CoordinateItem,
) -> Option<PointPanelVm> {
    let outline = &state.workspace.outline;
    let snapshot = &state.machine.snapshot;
    let device = snapshot.connection.device.as_ref();
    let telemetry = snapshot.telemetry.as_ref().filter(|_| device.is_some());
    let mut inspector = PointSubject {
        key: RowId::coordinate(&plate.id, coordinate).as_str().to_owned(),
        title: String::new(),
        name: None,
        model: None,
        readings: Vec::new(),
    };
    let position = |p: openspindle_ports::Position| XyzVm::of([p.x, p.y, p.z]);
    let (label, machine) = match coordinate {
        CoordinateItem::Machine => {
            ("Machine Position".to_owned(), telemetry.and_then(|t| t.machine).map(position))
        }
        CoordinateItem::WorkOffset => {
            ("Work Offset (G54)".to_owned(), telemetry.and_then(|t| t.work_origin).map(position))
        }
        CoordinateItem::WorkOrigin => (
            "Work Origin".to_owned(),
            coordinates::work_origin_machine(plate).map(|(x, y, z)| match z {
                Some(z) => XyzVm::of([x, y, z]),
                None => XyzVm::xy([x, y]),
            }),
        ),
        CoordinateItem::Anchor(id) => {
            let read = device.and(snapshot.anchors.value.as_ref())?;
            let anchor = read.anchors.iter().find(|anchor| anchor.id == *id)?;
            (anchor.name.clone(), Some(XyzVm::xy([anchor.x, anchor.y])))
        }
        CoordinateItem::Saved(id) => {
            let stored = outline.saved_positions.iter().find(|stored| stored.id == *id)?;
            let actions = coordinates::stored_actions(state, stored);
            inspector.name = Some(actions.rename);
            (stored.name.clone(), Some(XyzVm::of(stored.machine)))
        }
    };
    inspector.title = label;
    if let Some(wcs) = coordinates::wcs_value(state, plate, coordinate) {
        inspector.readings.push(shown("WCS", wcs));
    }
    if let Some(machine) = machine {
        inspector.readings.push(shown("Machine", machine));
    }
    Some(super::point_panel::panel(inspector))
}

/// `label`'s position as a read-only X, Y and Z row in millimetres.
pub(super) fn shown(label: &str, at: XyzVm) -> XyzRowVm {
    XyzRowVm { label: label.to_owned(), value: at, unit: Some("mm".to_owned()) }
}
