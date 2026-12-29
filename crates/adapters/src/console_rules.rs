//! The program rules for a console line: the domain's one list of program rules, run on the
//! line as it runs on a program, with the connected machine definition's own.

use openspindle_domain::machines::catalog::definition_for_device;
use openspindle_domain::rules::rules::rules_of;
use openspindle_domain::rules::stages::{ProgramStage, program_subject};
use openspindle_ports::{ConsoleRules, MachineReason, MachineSnapshot};
use openspindle_rules::{ReportedSeverity, RuleRun, run_rules};

/// The domain's program rules as the console's.
#[derive(Clone, Copy, Debug, Default)]
pub struct DomainConsoleRules;

impl ConsoleRules for DomainConsoleRules {
    fn refusal(&self, snapshot: &MachineSnapshot, line: &str) -> Option<MachineReason> {
        let kit = snapshot.connection.device.as_ref().and_then(|device| definition_for_device(&device.model));
        let rules = rules_of::<ProgramStage>(kit);
        let subject = program_subject(line, None);
        let run = RuleRun { level: ReportedSeverity::Error, ..RuleRun::default() };
        let failures = run_rules(&rules, [&subject], &run);
        let failure = failures.first()?;
        Some(MachineReason::LineBreaksRule { problem: failure.explain().problem })
    }
}
