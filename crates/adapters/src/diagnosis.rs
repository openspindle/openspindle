//! Machine diagnosis over the domain's rules and the machine's machine definition (`domain::diagnosis`): the
//! snapshot and the switches as the domain's evidence, its diagnosis rules run on it, and their failures as the ports' findings.

use std::time::{SystemTime, UNIX_EPOCH};

use openspindle_domain::diagnosis::evidence::MachineEvidence;
use openspindle_domain::diagnosis::resolution as domain;
use openspindle_domain::machines::catalog::definition_for_device;
use openspindle_domain::rules::rules::rules_of;
use openspindle_domain::rules::stages::DiagnosisStage;
use openspindle_ports::{
    Finding, FindingLevel, Inspection, MachineDiagnosis, MachineSnapshot, Resolution, SwitchReport,
};
use openspindle_rules::{ReportedSeverity, RuleRun, run_rules};

/// The domain's machine diagnosis.
#[derive(Clone, Copy, Debug, Default)]
pub struct DomainDiagnosis;

impl MachineDiagnosis for DomainDiagnosis {
    fn diagnose(&self, snapshot: &MachineSnapshot, switches: Option<&SwitchReport>) -> Vec<Finding> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64);
        // Only telemetry recent enough to decide on.
        let telemetry = snapshot.telemetry.as_ref().filter(|telemetry| telemetry.is_fresh(now));
        let kit = snapshot.connection.device.as_ref().and_then(|device| definition_for_device(&device.model));
        let evidence = MachineEvidence {
            telemetry,
            lockout: snapshot.lockout.as_ref().map(|lockout| lockout.reason.as_str()),
            definition: kit,
            switches,
        };
        // A device without a machine definition has only the rules for every machine.
        let rules = rules_of::<DiagnosisStage>(kit);
        run_rules(&rules, [&evidence], &RuleRun::default())
            .into_iter()
            .map(|result| {
                let found = result.finding();
                let text = found.text;
                Finding {
                    id: found.rule.to_owned(),
                    level: match found.severity {
                        ReportedSeverity::Error => FindingLevel::Error,
                        ReportedSeverity::Warning => FindingLevel::Warning,
                    },
                    title: text.details.title.unwrap_or_else(|| result.rule.label().to_owned()),
                    detail: [Some(text.problem), text.advice]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("\n"),
                    resolutions: found.fixes.iter().map(resolution).collect(),
                }
            })
            .collect()
    }
}

/// A resolution as the ports offer it.
fn resolution(resolution: &domain::Resolution) -> Resolution {
    match resolution {
        domain::Resolution::Command { label, command: which, afterwards } => Resolution::Command {
            label: label.clone(),
            command: which.clone(),
            afterwards: afterwards.clone(),
        },
        domain::Resolution::Reset { label } => Resolution::Reset { label: label.clone() },
        domain::Resolution::Stop { label } => Resolution::Stop { label: label.clone() },
        domain::Resolution::Inspect { label, inspection } => Resolution::Inspect {
            label: label.clone(),
            inspection: match inspection {
                domain::Inspection::Switches => Inspection::Switches,
            },
        },
    }
}
