//! Machine diagnosis: the findings, and the switches as last read for them.

use std::sync::Arc;

use openspindle_ports::{Finding, SwitchReport};

#[derive(Clone, Debug, Default)]
pub struct DiagnosisView {
    /// What the diagnosis port found in the latest snapshot and the switches.
    pub findings: Arc<Vec<Finding>>,
    pub switches: Option<SwitchReport>,
    /// The connection id and the machine's state ("Alarm:2") the switches were read in: they
    /// count only while both stay so.
    pub read_in: Option<(Option<String>, String)>,
    pub reading: bool,
    pub error: Option<String>,
}
