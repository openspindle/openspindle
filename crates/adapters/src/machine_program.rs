//! A setup's program as its machine moves through it, for
//! the moves the 3D view draws, the probing pictures and the plan's timing.

use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::motion::plan::time_program;
use openspindle_domain::setup::setup::Setup;
use openspindle_domain::workspace::firmware_setup::{firmware_setup, placed_firmware_setup};
use openspindle_nc::gcode::{GCodeProgram, GCodeSegment, parse_gcode};
use openspindle_ports::{MoveTiming, TimingBasis, TimingMachine};

/// The setup's program with its firmware's own moves (tool changes, probing, moves in machine
/// coordinates), placed by the setup's assembly; the program's own moves without a firmware (or a
/// machine definition).
pub(crate) fn machine_program(plate: &Setup, program: &GCodeProgram) -> Vec<GCodeSegment> {
    let Some(kit) = definition_for_setup(plate) else { return program.segments.clone() };
    let Some(firmware) = kit.firmware.as_ref() else { return program.segments.clone() };
    let setup = match firmware_setup(plate, kit) {
        Ok(setup) => setup,
        Err(problem) => {
            log::warn!("setup {}: its machine is not placed: {problem}", plate.id);
            return program.segments.clone();
        }
    };
    let mut preview = firmware.preview(&setup);
    parse_gcode(&program.source, Some(&program.name), Some(preview.as_mut())).segments
}

/// When each move of the setup's program `source` starts as its machine's planner runs them
/// (`time_program`): by `machine`'s configuration when it is given and of the setup's kind of
/// machine, else by the motion settings its firmware builds in. None when the setup's machine
/// has no firmware model (or no machine definition), or the program does not make `moves` moves (it is not the
/// one shown).
pub(crate) fn machine_timing(
    plate: &Setup,
    source: &str,
    moves: usize,
    machine: Option<TimingMachine<'_>>,
) -> Option<MoveTiming> {
    let kit = definition_for_setup(plate)?;
    let firmware = kit.firmware.as_ref()?;
    let mut preview = firmware.preview(&placed_firmware_setup(plate, kit)?);
    let program = parse_gcode(source, None, Some(preview.as_mut()));
    if program.segments.len() != moves {
        log::warn!("timing: the program makes {} moves, not the {moves} shown", program.segments.len());
        return None;
    }
    let model = &firmware.motion;
    let own = machine.filter(|machine| kit.is_for(machine.model));
    let (limits, basis) = match own {
        Some(machine) => {
            let configuration = machine.configuration;
            let limits = (model.limits)(Some(&configuration.content), Some(&configuration.revision));
            (limits, TimingBasis::MachineConfiguration)
        }
        None => (model.defaults.clone(), TimingBasis::FirmwareDefaults),
    };
    let timing = time_program(&program.segments, program.lines.iter().map(String::as_str), model, &limits);
    log::debug!("timed {moves} moves by {}: {:.1} s", limits.key, timing.total);
    Some(MoveTiming {
        start_s: timing.start.iter().map(|start| *start as f32).collect(),
        duration_s: timing.duration.into(),
        total_s: timing.total as f32,
        basis,
    })
}
