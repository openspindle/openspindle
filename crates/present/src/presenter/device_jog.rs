//! The Device Jog card (P07).

use openspindle_app::{AppState, Command, DeviceCmd};
use openspindle_ports::{Axis, GoToTarget, MachineCommand};

use super::{action, card_header, machine};
use crate::format::measurement;
use crate::icon::IconId;
use crate::vm::Availability;
use crate::vm::{ActionVm, JogButtonVm, JogKey, JogVm, SelectFieldVm, ToggleGroupVm, ToggleVm};

/// Why the jog buttons wait: the connected machine's machine definition says no steps or speeds.
const NO_JOG: &str = "This machine's jog steps are not known.";

pub(super) fn vm(state: &AppState) -> JogVm {
    let snapshot = &state.machine.snapshot;
    let limits = snapshot.limits;
    // The steps and speeds the machine's machine definition offers, those its limits allow.
    let jog = state.connected_definition().map(|kit| &kit.jog);
    let steps: Vec<f64> = jog
        .map_or(&[][..], |jog| &jog.steps)
        .iter()
        .copied()
        .filter(|&step| limits.is_none_or(|l| step >= l.jog_min_distance && step <= l.jog_max_distance))
        .collect();
    let speeds: Vec<f64> = jog
        .map_or(&[][..], |jog| &jog.speeds)
        .iter()
        .copied()
        .filter(|&speed| {
            limits.is_none_or(|l| speed >= l.jog_min_speed_scale && speed <= l.jog_max_speed_scale)
        })
        .collect();
    // The one the user chose while the machine allows it, else the machine definition's, else the first.
    let pick = |choices: &[f64], chosen: Option<f64>, preferred: Option<f64>| {
        [chosen, preferred]
            .into_iter()
            .flatten()
            .find(|value| choices.contains(value))
            .or(choices.first().copied())
    };
    let device = &state.device;
    let keys = device.jog_keys;
    let step = pick(&steps, device.jog_step, jog.map(|jog| jog.step));
    let speed = pick(&speeds, device.jog_speed, jog.map(|jog| jog.speed));
    let step_choice = |value: f64| {
        (Some(value) == step, action(state, measurement(value), Command::Device(DeviceCmd::JogStep(value))))
    };
    let speed_label = |value: f64| format!("{}%", (value * 100.0).round());
    let speed_choice = |value: f64| {
        (Some(value) == speed, action(state, speed_label(value), Command::Device(DeviceCmd::JogSpeed(value))))
    };
    // The pad is three rows: Y− on top, X− and X+ in the middle, Y+ at the bottom, Z+ and Z− in a
    // column of their own. A machine whose control layout says Y+ points away from its user puts
    // Y+ on top instead.
    let y_down = snapshot.control_layout.is_none_or(|layout| layout.y_positive_down);
    let (y_plus, y_minus) = match y_down {
        true => (JogKey::Down, JogKey::Up),
        false => (JogKey::Up, JogKey::Down),
    };
    let button = |axis: Axis, direction: f64, label: &'static str, tooltip: &'static str, key: JogKey| {
        let action = match step.zip(speed) {
            Some((step, speed)) => {
                let jog =
                    machine(MachineCommand::Jog { axis, distance: step * direction, speed_scale: speed });
                action(state, label, jog)
            }
            None => {
                let jog = machine(MachineCommand::Jog { axis, distance: 0.0, speed_scale: 0.0 });
                ActionVm::new(label, jog, Availability::unavailable(NO_JOG))
            }
        };
        JogButtonVm { axis, key, action: action.with_tooltip(tooltip) }
    };
    let go_to = |target: GoToTarget, label: &str, tooltip: String| {
        action(state, label, machine(MachineCommand::GoTo { target })).with_tooltip(tooltip)
    };
    let past_clearance = |label: &str| format!("Move Z to clearance, then XY to {label}.");
    JogVm {
        header: card_header("Jog"),
        home: action(state, "Home", machine(MachineCommand::Home)).with_icon(IconId::House),
        buttons: vec![
            button(Axis::Y, 1.0, "Y+", "Jog Y Positive", y_plus),
            button(Axis::X, -1.0, "X−", "Jog X Negative", JogKey::Left),
            button(Axis::X, 1.0, "X+", "Jog X Positive", JogKey::Right),
            button(Axis::Y, -1.0, "Y−", "Jog Y Negative", y_minus),
            button(Axis::Z, 1.0, "Z+", "Jog Z Positive", JogKey::ZUp),
            button(Axis::Z, -1.0, "Z−", "Jog Z Negative", JogKey::ZDown),
        ],
        step_label: "Step (mm)",
        steps: ToggleGroupVm::marked(steps.into_iter().map(step_choice).collect()),
        speed: SelectFieldVm::marked("Jog Speed", speeds.into_iter().map(speed_choice).collect())
            .with_hint("Share of the axes' maximum rate."),
        go_to_label: "Go to",
        clearance: go_to(GoToTarget::Clearance, "Clearance", "Move Z to clearance.".to_owned()),
        origin: go_to(GoToTarget::Origin, "Origin", past_clearance("Origin")),
        anchor_1: go_to(GoToTarget::Anchor1, "Anchor 1", past_clearance("Anchor 1")),
        anchor_2: go_to(GoToTarget::Anchor2, "Anchor 2", past_clearance("Anchor 2")),
        start: None,
        pick: None,
        pick_tooltip: "Pick a point in the 3D view to move to",
        keys: ToggleVm {
            label: "Keyboard Jogging".to_owned(),
            hint: None,
            on: Some(keys),
            action: action(state, "Keyboard Jogging", Command::Device(DeviceCmd::JogKeys(!keys)))
                .with_icon(IconId::Keyboard)
                .with_tooltip("Keyboard Jogging: the arrow keys jog X and Y, Page Up and Page Down jog Z."),
        },
    }
}
