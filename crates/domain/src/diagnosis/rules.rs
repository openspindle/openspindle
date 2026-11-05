//! What every machine is diagnosed for: a Stop it did not confirm, the E-stop, and
//! an alarm, as the machine's machine definition names it.

use std::sync::LazyLock;

use openspindle_machine_contract::commands::MachineCommand;
use openspindle_machine_contract::telemetry::MachineState;
use openspindle_rules::{RuleFixes, RuleText};

use crate::machines::definition::{AlarmClear, MachineAlarm};
use crate::rules::stages::{DiagnosisDetails, DiagnosisStage, StageRule};

use super::evidence::MachineEvidence;
use super::resolution::Resolution;
use openspindle_nc::numbers::number_text;

/// Why the machine is halted: the first finding of the chain decides, and the rules after it
/// assume it passed. The E-stop comes first, as the alarm it leaves may name another cause; then
/// the machines' own findings for their alarms (their machine definitions' rules), the generic alarm last.
pub const ALARM_CHAIN: &str = "alarm";

/// The alarm code the machine reports while halted; None while it is not.
pub fn alarm_code(evidence: &MachineEvidence<'_>) -> Option<f64> {
    evidence
        .telemetry
        .filter(|telemetry| telemetry.state == MachineState::Alarm)
        .and_then(|telemetry| telemetry.alarm)
}

pub static UNLOCK: LazyLock<Resolution> = LazyLock::new(|| Resolution::Command {
    label: "Unlock".to_string(),
    command: MachineCommand::Unlock,
    afterwards: Some("Home the machine before running a program: its position may have changed.".to_string()),
});

fn reset() -> Resolution {
    Resolution::Reset { label: "Reset".to_string() }
}

/// What clears an alarm once its cause is fixed, and what to do then.
fn clearing(clear: AlarmClear) -> (&'static str, Vec<Resolution>) {
    match clear {
        AlarmClear::Unlock => {
            ("Once its cause is fixed, unlock the machine, and home it before running.", vec![UNLOCK.clone()])
        }
        AlarmClear::Reset => ("Once its cause is fixed, reset the machine to clear it.", vec![reset()]),
        AlarmClear::Power => ("Once its cause is fixed, switch the machine off and on to clear it.", vec![]),
    }
}

/// A code as text; `null` for none.
fn code_text(code: Option<f64>) -> String {
    code.map_or_else(|| "null".to_owned(), number_text)
}

/// The alarm the machine reports, as its machine definition names it; None for a code it does not.
fn alarm_of<'a>(evidence: &MachineEvidence<'a>) -> Option<&'a MachineAlarm> {
    let code = alarm_code(evidence)?;
    if code.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&code) {
        return None;
    }
    evidence.definition?.alarms.get(&(code as u32))
}

fn unconfirmed_stop<'a>() -> StageRule<DiagnosisStage<'a>> {
    StageRule::<DiagnosisStage>::error(
        "diagnosis/lockout",
        "Stop Not Confirmed",
        "When the machine did not confirm a Stop, nothing but Stop goes until one is confirmed or the machine is connected again.",
        |evidence, _| evidence.lockout.is_none(),
        |failure| RuleText::problem(failure.first.lockout.unwrap_or("")),
    )
    .fixes(RuleFixes { offer: |_| vec![Resolution::Stop { label: "Stop".to_string() }], apply: None })
}

fn estop<'a>() -> StageRule<DiagnosisStage<'a>> {
    StageRule::<DiagnosisStage>::error(
        "diagnosis/estop",
        "E-Stop Pressed",
        "With the E-stop pressed the motors are off: nothing moves, and homing fails. A machine halted already keeps the alarm it had, which may name another cause.",
        |evidence, _| evidence.telemetry.and_then(|telemetry| telemetry.estop) != Some(true),
        |failure| RuleText {
            problem: "The E-stop is pressed, so the motors are off: the machine cannot move or home."
                .to_string(),
            advice: Some(
                if alarm_code(failure.first).is_none() {
                    "Release it to move the machine again."
                } else {
                    "Release it, then unlock the machine and home it."
                }
                .to_string(),
            ),
            worst: None,
            details: DiagnosisDetails::default(),
        },
    )
    .chain(ALARM_CHAIN)
    .fixes(RuleFixes {
        offer: |failure| if alarm_code(failure.first).is_none() { vec![] } else { vec![UNLOCK.clone()] },
        apply: None,
    })
}

fn alarm<'a>() -> StageRule<DiagnosisStage<'a>> {
    StageRule::<DiagnosisStage>::error(
        "diagnosis/alarm",
        "Machine Alarm",
        "A halted machine says why: the code it reports, named as OpenSpindle knows that machine's codes, and what clears it.",
        |evidence, _| alarm_code(evidence).is_none(),
        |failure| {
            let code = code_text(alarm_code(failure.first));
            let Some(named) = alarm_of(failure.first) else {
                return RuleText {
                    problem: "The machine halted with an alarm OpenSpindle does not name.".to_string(),
                    advice: Some(clearing(AlarmClear::Unlock).0.to_string()),
                    worst: None,
                    details: DiagnosisDetails { title: Some(format!("Machine alarm {code}")) },
                };
            };
            RuleText {
                problem: named.meaning.to_string(),
                advice: Some(clearing(named.clear).0.to_string()),
                worst: None,
                details: DiagnosisDetails { title: Some(format!("{} (alarm {code})", named.name)) },
            }
        },
    )
    .chain(ALARM_CHAIN)
    .fixes(RuleFixes {
        offer: |failure| clearing(alarm_of(failure.first).map_or(AlarmClear::Unlock, |named| named.clear)).1,
        apply: None,
    })
}

/// What every machine is diagnosed for, before the machines' own alarm findings.
pub fn diagnosis_rules<'a>() -> Vec<StageRule<DiagnosisStage<'a>>> {
    vec![unconfirmed_stop(), estop()]
}

/// The generic alarm, after the machines' own alarm findings in its chain.
pub fn alarm_rules<'a>() -> Vec<StageRule<DiagnosisStage<'a>>> {
    vec![alarm()]
}
