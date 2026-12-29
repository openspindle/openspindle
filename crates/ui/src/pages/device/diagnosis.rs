//! The machine diagnosis: an alert per finding, its meaning and advice, then the actions that
//! resolve it. Nothing without a finding.

use egui::Ui;
use openspindle_present::DiagnosisVm;

use crate::Intents;
use crate::widgets::alert_vm;

pub fn show(ui: &mut Ui, vm: &DiagnosisVm, out: &mut Intents) {
    for (n, finding) in vm.findings.iter().enumerate() {
        ui.push_id(n, |ui| alert_vm(ui, finding, out));
    }
}
