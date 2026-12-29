//! The Device Position card (P02), the Zero question and the Set work offset dialog

use openspindle_app::{AppState, Dialog, availability};
use openspindle_ports::{Axis, MachineCommand, Position};

use super::{action, cancel, card_header, machine, shell};
use crate::IconId;
use crate::format::number_text;
use crate::vm::{
    ActionVm, AxisVm, ConfirmVm, CoordinatesVm, NumberFieldVm, ReadingLead, ReadingVm, ReadoutVm,
    SetWorkOffset, SetWorkOffsetVm, SubmitVm, TouchOff, TouchOffVm, XyzVm,
};

const ORIGIN_HINT: &str = "The work origin in machine coordinates.";

const X_HINT: &str = "The work origin's position in machine X.";
const Y_HINT: &str = "The work origin's position in machine Y.";

/// What an axis's work position is; setting Z also clears the tool length offset.
fn work_hint(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "The tool's position in work X.",
        Axis::Y => "The tool's position in work Y.",
        Axis::Z => "The tool's position in work Z. Setting it clears the tool length offset.",
    }
}

pub(super) fn vm(state: &AppState) -> CoordinatesVm {
    let telemetry = state.machine.snapshot.telemetry.as_ref();
    // A position in mm; nothing while the machine has not reported it.
    let at = |position: Option<Position>, axis: Axis| match position {
        Some(position) => (number_text(Some(position.axis(axis)), 3), "mm"),
        None => (String::new(), ""),
    };
    let row = |label: &str, (value, unit): (String, &'static str)| ReadingVm::new(label, value, unit);
    let axes = Axis::ALL
        .iter()
        .map(|&axis| {
            let name = crate::format::axis_letter(axis);
            let (work_value, work_unit) = at(telemetry.and_then(|t| t.work), axis);
            let work = match work_unit.is_empty() {
                true => String::new(),
                false => format!("{work_value} {work_unit}"),
            };
            let set = machine(MachineCommand::TouchOff { axis, position: 0.0 });
            AxisVm {
                axis,
                label: format!("Work {name}"),
                hint: work_hint(axis),
                readout: ReadoutVm {
                    reading: ReadingVm::new("Work", work_value, work_unit).with_lead(ReadingLead::Axis(axis)),
                    rows: vec![
                        row("Machine", at(telemetry.and_then(|t| t.machine), axis)),
                        row("Work Offset", at(telemetry.and_then(|t| t.work_origin), axis))
                            .with_hint(ORIGIN_HINT),
                    ],
                },
                zero: action(
                    state,
                    format!("Zero {name}"),
                    machine(MachineCommand::Zero { axes: vec![axis] }),
                )
                .with_icon(IconId::Crosshair),
                touch_off: TouchOffVm {
                    field: NumberFieldVm::typed(format!("Touch Off {name}"), None)
                        .with_axis(Some(axis))
                        .with_unit(Some("mm"))
                        .with_placeholder(work.clone())
                        .with_problems("Enter a work position.", "Enter a work position."),
                    set: SubmitVm::new("Set", availability(state, &set).into(), TouchOff::new(axis)),
                },
            }
        })
        .collect();
    CoordinatesVm {
        header: card_header("Position").with_action(from_setup(state)).with_action(zero_all(state)),
        axes,
    }
}

/// "Set Work Offset…": opens Set Work Offset, as the app allows it (a setup, and the machine's
/// SetWorkOffset).
fn from_setup(state: &AppState) -> ActionVm {
    action(state, "Set Work Offset…", shell(openspindle_app::ShellCmd::OpenDialog(Dialog::SetWorkOffset)))
        .with_icon(IconId::LayoutDashboard)
}

/// "Zero XYZ": only opens the question, as available as the machine's Zero.
fn zero_all(state: &AppState) -> ActionVm {
    let open = Dialog::ConfirmZero(Axis::ALL.to_vec());
    action(state, "Zero XYZ", shell(openspindle_app::ShellCmd::OpenDialog(open))).with_icon(IconId::Crosshair)
}

/// "Zero XYZ" before zeroing `axes` (inline confirmation, as a dialog): Cancel, and the Zero
/// itself.
pub(super) fn zero_dialog(state: &AppState, axes: &[Axis]) -> ConfirmVm {
    let names: String = axes.iter().map(|&axis| crate::format::axis_letter(axis)).collect();
    ConfirmVm {
        title: format!("Zero {names}"),
        body: String::new(),
        actions: vec![
            cancel(state),
            action(state, "Zero", machine(MachineCommand::Zero { axes: axes.to_vec() })),
        ],
        destructive: false,
        outside_closes: true,
    }
}

pub(super) fn set_work_offset_dialog(state: &AppState) -> SetWorkOffsetVm {
    let telemetry = state.machine.snapshot.telemetry.as_ref();
    let live = telemetry.and_then(|telemetry| telemetry.work_origin).map(|at| [at.x, at.y]);
    SetWorkOffsetVm {
        title: "Set Work Offset",
        entries: state.device.origin_at.or(live).map(XyzVm::xy),
        x: coordinate(Axis::X, "Machine X", X_HINT),
        y: coordinate(Axis::Y, "Machine Y", Y_HINT),
        set: SubmitVm::new(
            "Set Work Offset",
            availability(state, &machine(MachineCommand::SetWorkOffset { x: 0.0, y: 0.0, z: None })).into(),
            SetWorkOffset,
        ),
        cancel: cancel(state),
    }
}

/// A machine coordinate's field in the Set Work Offset dialog, explained by `hint`, mm; refused
/// while it is not a number.
fn coordinate(axis: Axis, label: &str, hint: &str) -> NumberFieldVm {
    NumberFieldVm::typed(label, None)
        .with_key(crate::format::axis_letter(axis))
        .with_hint(Some(hint))
        .with_unit(Some("mm"))
        .with_problems(ENTER_X_Y, ENTER_X_Y)
}

/// What Set work offset says while X or Y is not a number.
const ENTER_X_Y: &str = "Enter machine X and Y.";
