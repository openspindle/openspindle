//! The Device Accessories card (P08): beep, the work light's timer, the vacuum and its power;
//! and the camera's video size, which the Camera card shows.

use openspindle_app::{AppState, Command, ConfigurationOp, ConfigurationTarget, MachineCmd, writable};
use openspindle_ports::{
    ConfigurationChange, FirmwareConfiguration, MachineCommand, PictureSize, VACUUM_DEFAULT_POWER_RANGE,
    WriteConfigurationRequest,
};

use super::{action, card_header, machine};
use crate::vm::Availability;
use crate::vm::{
    AccessoriesVm, ActionVm, FieldGroupVm, FieldKindVm, FieldVm, NumberFieldVm, NumberTarget, SelectFieldVm,
    SubmitVm, TYPE_A_POWER, ToggleVm, VacuumPowerVm, VacuumSave, WorkLightTarget,
};

const INACTIVITY_TIMER_HINT: &str = "Turns the light off after this many minutes of machine inactivity while \
     OpenSpindle is connected. 0 means never.";
/// Why the vacuum power waits, and why the video size does.
const READING: &str = "Reading configuration…";
const SAVING_VIDEO_SIZE: &str = "Saving the video size…";

pub(super) fn vm(state: &AppState) -> AccessoriesVm {
    let telemetry = state.machine.snapshot.telemetry.as_ref();
    let beep = telemetry.and_then(|t| t.beep_on);
    let follow = telemetry.and_then(|t| t.vacuum_auto);
    let vacuum = telemetry.and_then(|t| t.vacuum_on);
    AccessoriesVm {
        header: card_header("Accessories"),
        groups: vec![
            FieldGroupVm::new(vec![switch(
                state,
                "Beep",
                beep,
                MachineCommand::Beep { enabled: !beep.unwrap_or(false) },
            )]),
            work_light(state),
            FieldGroupVm::titled(
                "Vacuum",
                vec![
                    switch(state, "On", vacuum, MachineCommand::Vacuum { enabled: !vacuum.unwrap_or(false) }),
                    FieldVm::new(FieldKindVm::Switch(
                        toggle(
                            state,
                            "Auto Vacuum",
                            follow,
                            MachineCommand::VacuumAuto { enabled: !follow.unwrap_or(false) },
                        )
                        .with_hint("Turns the vacuum on with the spindle."),
                    )),
                ],
            ),
        ],
        vacuum_power: vacuum_power(state),
    }
}

fn toggle(state: &AppState, label: &str, on: Option<bool>, command: MachineCommand) -> ToggleVm {
    ToggleVm { hint: None, label: label.to_owned(), on, action: action(state, label, machine(command)) }
}

/// A switch's row.
fn switch(state: &AppState, label: &str, on: Option<bool>, command: MachineCommand) -> FieldVm {
    FieldVm::new(FieldKindVm::Switch(toggle(state, label, on, command)))
}

fn work_light(state: &AppState) -> FieldGroupVm {
    let prefs = state.prefs.prefs.work_light;
    let on = state.machine.snapshot.telemetry.as_ref().and_then(|t| t.light_on);
    let target = WorkLightTarget { prefs };
    let inactivity = NumberFieldVm::new(
        "Inactivity Timer",
        Some(f64::from(prefs.inactivity_minutes)),
        NumberTarget::WorkLight(target),
    )
    .with_hint(Some(INACTIVITY_TIMER_HINT))
    .with_unit(Some("min"))
    .with_range(Some((0.0, 1440.0)))
    .whole(true);
    FieldGroupVm::titled(
        "Work Light",
        vec![
            switch(state, "Light", on, MachineCommand::Light { enabled: !on.unwrap_or(false) }),
            FieldVm::new(FieldKindVm::Number(inactivity)),
        ],
    )
}

/// The configuration read on the current connection, if any.
fn configuration(state: &AppState) -> Option<&FirmwareConfiguration> {
    let connection = state.machine.snapshot.connection.id.as_deref()?;
    state.configuration.configuration.as_ref().filter(|c| c.connection_id == connection)
}

/// Saving `change` to the configuration as it was read.
fn write(configuration: &FirmwareConfiguration, change: ConfigurationChange) -> Command {
    Command::Machine(MachineCmd::WriteConfiguration(WriteConfigurationRequest {
        change,
        revision: configuration.revision.clone(),
        connection_id: configuration.connection_id.clone(),
    }))
}

/// Whether a change of `key` is being saved.
fn writing(state: &AppState, key: &str) -> bool {
    matches!(
        &state.configuration.pending,
        Some((_, ConfigurationOp::Write(ConfigurationTarget::Key(k)))) if k == key
    )
}

/// How the last save of a change of `key` went.
fn last_write<'a>(state: &'a AppState, key: &str) -> Option<&'a Result<(), String>> {
    let (target, result) = state.configuration.last_write.as_ref()?;
    matches!(target, ConfigurationTarget::Key(k) if k == key).then_some(result)
}

/// Whether the configuration is being read.
fn reading(state: &AppState) -> bool {
    matches!(state.configuration.pending, Some((_, ConfigurationOp::Read)))
}

fn read_action(state: &AppState) -> ActionVm {
    action(state, "Reload", Command::Machine(MachineCmd::ReadConfiguration))
}

fn vacuum_power(state: &AppState) -> VacuumPowerVm {
    let range = VACUUM_DEFAULT_POWER_RANGE;
    let configuration = configuration(state);
    let save: Availability = writable(state, &key(ConfigurationTarget::VACUUM_DEFAULT_POWER)).into();
    let saving = writing(state, ConfigurationTarget::VACUUM_DEFAULT_POWER);
    let last = last_write(state, ConfigurationTarget::VACUUM_DEFAULT_POWER);
    let read_failed = configuration.is_none() && state.configuration.error.is_some();
    let failed = read_failed || matches!(last, Some(Err(_)));
    // While the configuration is read, the field waits for it.
    let input = match reading(state) {
        true => Availability::unavailable(READING),
        false => save.clone(),
    };
    let saved = configuration.and_then(|c| c.vacuum_default_power);
    let saved_text = saved.map(|value| crate::format::number_text(Some(value), 0)).unwrap_or_default();
    let field = NumberFieldVm::typed("Vacuum Power", None)
        .with_hint(Some("Power when the vacuum turns on."))
        .with_unit(Some("%"))
        .with_placeholder(saved_text)
        .with_range(Some((f64::from(*range.start()), f64::from(*range.end()))))
        .whole(true)
        .with_problems(TYPE_A_POWER, TYPE_A_POWER)
        .with_availability(input);
    let save = match saving {
        true => Availability::pending("Saving the vacuum power…"),
        false => save,
    };
    let base = configuration.map(|c| (c.revision.clone(), c.connection_id.clone()));
    VacuumPowerVm {
        field,
        saved,
        save: SubmitVm::new("Save", save, VacuumSave::new(saved, base)),
        reload: failed.then(|| read_action(state)),
    }
}

/// The target of a change of the configuration's `name` key.
fn key(name: &str) -> ConfigurationTarget {
    ConfigurationTarget::Key(name.to_owned())
}

/// "640 × 480", with its aspect ratio when that is not the camera's whole picture's (`picture`,
/// its largest size): "1280 × 720 (16:9)".
fn size_label(size: PictureSize, picture: Option<PictureSize>) -> String {
    let ratio = |PictureSize { width, height }: PictureSize| {
        let gcd = gcd(width, height).max(1);
        (width / gcd, height / gcd)
    };
    let PictureSize { width, height } = size;
    match picture.map(ratio) {
        Some(whole) if whole != ratio(size) => {
            let (w, h) = ratio(size);
            format!("{width} × {height} ({w}:{h})")
        }
        _ => format!("{width} × {height}"),
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    match b {
        0 => a,
        b => gcd(b, a % b),
    }
}

/// The camera's video size, for a machine with a camera whose configuration the app can read.
pub(super) fn video_size(state: &AppState) -> Option<SelectFieldVm> {
    let features = state.machine.snapshot.features?;
    if !(features.camera && features.configuration) {
        return None;
    }
    let configuration = configuration(state);
    let current = configuration.and_then(|c| c.camera_picture);
    // The stream sizes the connected machine's machine definition says its camera takes.
    let camera = state.connected_definition().map_or(&[][..], |kit| &kit.camera_pictures);
    let listed = configuration.map(|_| camera.to_vec()).unwrap_or_default();
    let picture = listed.iter().copied().max_by_key(|size| u64::from(size.width) * u64::from(size.height));
    // The camera's sizes with their ratios; a size the configuration sets that is not among them
    // is added as it is.
    let mut sizes: Vec<(PictureSize, String)> =
        listed.iter().map(|&size| (size, size_label(size, picture))).collect();
    if let Some(current) = current
        && !listed.contains(&current)
    {
        sizes.push((current, size_label(current, None)));
    }
    let saving = writing(state, ConfigurationTarget::CAMERA_PICTURE);
    let availability = match saving {
        true => Availability::unavailable(SAVING_VIDEO_SIZE),
        false => writable(state, &key(ConfigurationTarget::CAMERA_PICTURE)).into(),
    };
    let sizes = sizes
        .into_iter()
        .map(|(size, label)| {
            let command = match configuration {
                Some(configuration) => {
                    write(configuration, ConfigurationChange::CameraPicture { camera_picture: size })
                }
                None => Command::Machine(MachineCmd::ReadConfiguration),
            };
            (current == Some(size), ActionVm::new(label, command, availability.clone()))
        })
        .collect();
    Some(SelectFieldVm::marked("Video Size", sizes))
}
