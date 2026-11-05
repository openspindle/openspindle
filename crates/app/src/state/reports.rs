//! Error reports this run, as the reports port lists them.

use std::sync::Arc;

use openspindle_ports::host::ReportSummary;

#[derive(Clone, Debug)]
pub struct ReportsView {
    pub reports: Arc<[ReportSummary]>,
    /// The Error ID whose Send is under way.
    pub sending: Option<String>,
}

impl Default for ReportsView {
    fn default() -> Self {
        Self { reports: Arc::from(Vec::new()), sending: None }
    }
}
