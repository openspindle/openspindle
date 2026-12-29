//! The Z1's own diagnosis findings: its homing alarm, in the alarm chain, and its
//! home switches.

use openspindle_machine_contract::switches::{HomeSwitch, SwitchAxis};
use openspindle_rules::{RuleFixes, RuleText};

use crate::diagnosis::evidence::MachineEvidence;
use crate::diagnosis::resolution::{Inspection, Resolution};
use crate::diagnosis::rules::{ALARM_CHAIN, UNLOCK, alarm_code};
use crate::machines::makera_z1::alarms::Z1_ALARMS;
use crate::rules::stages::{DiagnosisDetails, DiagnosisStage, StageRule};

/// HOME_FAIL (Kernel.h).
const HOMING_FAILED: u32 = 2;

/// The machines these rules hold for.
/// The X, Y and Z home switches the last inspection read; None before one. A's reads closed
/// without a rotary module, and homing then skips it (Endstops::home), so it tells nothing here.
fn home_switches(evidence: &MachineEvidence<'_>) -> Option<Vec<HomeSwitch>> {
    evidence.switches.map(|switches| {
        switches
            .homes
            .iter()
            .filter(|home| matches!(home.axis, SwitchAxis::X | SwitchAxis::Y | SwitchAxis::Z))
            .copied()
            .collect()
    })
}

fn closed_switches(evidence: &MachineEvidence<'_>) -> Vec<HomeSwitch> {
    home_switches(evidence).unwrap_or_default().into_iter().filter(|home| home.closed).collect()
}

fn axis_name(axis: SwitchAxis) -> &'static str {
    match axis {
        SwitchAxis::X => "X",
        SwitchAxis::Y => "Y",
        SwitchAxis::Z => "Z",
        SwitchAxis::A => "A",
        SwitchAxis::B => "B",
        SwitchAxis::C => "C",
    }
}

fn axes_text(homes: &[HomeSwitch]) -> String {
    homes.iter().map(|home| axis_name(home.axis)).collect::<Vec<_>>().join(", ")
}

fn read_switches(evidence: &MachineEvidence<'_>) -> Resolution {
    Resolution::Inspect {
        label: if evidence.switches.is_some() { "Read Again" } else { "Read Switches" }.to_owned(),
        inspection: Inspection::Switches,
    }
}

/// What to look at next, by what the switches read.
fn homing_advice(evidence: &MachineEvidence<'_>) -> &'static str {
    if home_switches(evidence).is_none() {
        return "Read the switches: away from home, every home switch should read open.";
    }
    if !closed_switches(evidence).is_empty() {
        return "Free the home switch that reads closed, then unlock the machine and home it again.";
    }
    "Every home switch reads open, as it should away from home. Watch the next homing: Z rises first, then X and Y. The axis that stops short or keeps pushing is the one to check: press its switch by hand and read again, and it should read closed."
}

fn homing_failed<'a>() -> StageRule<DiagnosisStage<'a>> {
    StageRule::<DiagnosisStage>::error(
        "diagnosis/z1-homing-failed",
        "Homing Failed",
        "Homing failed (alarm 2): what the home switches read tells a blocked axis from a switch that does not close.",
        |evidence, _| alarm_code(evidence) != Some(f64::from(HOMING_FAILED)),
        |failure| {
            let (name, meaning) =
                Z1_ALARMS.get(&HOMING_FAILED).map_or(("", ""), |alarm| (alarm.name, alarm.meaning));
            RuleText {
                problem: meaning.to_owned(),
                advice: Some(homing_advice(failure.first).to_owned()),
                worst: None,
                details: DiagnosisDetails { title: Some(format!("{name} (alarm {HOMING_FAILED})")) },
            }
        },
    )
    .chain(ALARM_CHAIN)
    .fixes(RuleFixes {
        offer: |failure| vec![read_switches(failure.first), UNLOCK.clone()],
        apply: None,
    })
}

fn home_switch_closed<'a>() -> StageRule<DiagnosisStage<'a>> {
    StageRule::<DiagnosisStage>::warning(
        "diagnosis/z1-home-switch-closed",
        "Home Switch Reads Closed",
        "A home switch reads closed only while its axis sits at it; away from it, the switch is stuck or held, or its cable is damaged.",
        |evidence, _| closed_switches(evidence).is_empty(),
        |failure| {
            let closed = closed_switches(failure.first);
            let title = if closed.len() == 1 {
                format!("{} home switch reads closed", axes_text(&closed))
            } else {
                format!("{} home switches read closed", axes_text(&closed))
            };
            RuleText {
                problem: "A home switch reads closed only while its axis sits at it. Away from it, the switch is stuck or held, or its cable is damaged.".to_owned(),
                advice: Some("Check the switch and its cable, then read the switches again.".to_owned()),
                worst: None,
                details: DiagnosisDetails { title: Some(title) },
            }
        },
    )
    .fixes(RuleFixes { offer: |failure| vec![read_switches(failure.first)], apply: None })
}

/// The Z1's own findings: its homing alarm, in the alarm chain, and its home switches.
pub fn z1_diagnosis_rules<'a>() -> Vec<StageRule<DiagnosisStage<'a>>> {
    vec![homing_failed(), home_switch_closed()]
}
