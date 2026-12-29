//! What a finished inspection measured, from the contacts the machine reported: the setup's one
//! inspection, its method's reader of the contacts (`InspectionMethod::contacts`) and the
//! domain's fit (`inspection_report`), as the ports carry it.

use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::operations::operation::{OperationSource, ProbingSource};
use openspindle_domain::probing::strategies::method_for;
use openspindle_domain::probing::strategy::TaskMethod;
use openspindle_domain::probing::tasks::inspection::fit::{
    InspectionReport as DomainReport, InspectionResult, inspection_report,
};
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_ports::{InspectionReport, JobMeasurement, SetupId};

use openspindle_domain::probing::tasks::origin::result::probe_ball;

/// What an inspection of `setup` measured: None unless the setup has one inspection, its
/// machine's method reads the contacts, and they fit a line or a rectangle.
pub(crate) fn report(
    state: &WorkspaceState,
    plate: &SetupId,
    measurement: &JobMeasurement,
) -> Option<InspectionReport> {
    let JobMeasurement::Contacts { contacts, .. } = measurement else {
        return None;
    };
    let plate = state.setups.iter().find(|item| item.id == plate.0)?;
    let mut inspections = plate.operations.iter().filter_map(|operation| match &operation.source {
        OperationSource::Probing(source @ ProbingSource::Inspection(inspection)) => {
            Some((operation, source, inspection))
        }
        _ => None,
    });
    // The contacts do not say which operation made them: only a setup with one is answered.
    let (operation, source, inspection) = inspections.next()?;
    if inspections.next().is_some() {
        return None;
    }
    let machine = definition_for_setup(plate)?.probing.as_ref()?;
    let TaskMethod::Inspection(method) = method_for(source, machine, Some(plate))? else { return None };
    let sides = (method.contacts)(&inspection.params, contacts)?;
    let ball = probe_ball(state, plate, operation, inspection.probe)?;
    let report = inspection_report(&inspection.params, &sides, ball)?;
    Some(ports_report(&report, inspection.params.size))
}

/// The domain's report as the ports carry it; a rectangle without a nominal size has `nominal`.
pub(crate) fn ports_report(report: &DomainReport, nominal: [f64; 2]) -> InspectionReport {
    let result = match report.result {
        InspectionResult::Line(line) => openspindle_ports::InspectionResult::Line {
            angle: line.angle,
            straightness: line.straightness,
            points: line.points,
        },
        InspectionResult::Rectangle(rectangle) => openspindle_ports::InspectionResult::Rectangle {
            size: rectangle.size,
            nominal: report.nominal.unwrap_or(nominal),
            centre: rectangle.centre,
            squareness: rectangle.squareness,
        },
    };
    InspectionReport { result, tolerance: report.tolerance, pass: report.pass }
}
