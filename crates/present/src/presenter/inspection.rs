//! An inspection's result as rows and a badge, the same on the job's stage and in an interactive
//! flow's outcome: Straightness and Angle for a straightness inspection, Size X, Size Y, Centre and
//! Squareness for a rectangle, and Pass or Fail within the tolerance where one is set.

use openspindle_ports::{InspectionReport, InspectionResult};

use crate::vm::{BadgeVm, ReadingVm, Tone};

fn row(label: &str, value: String, unit: &str) -> ReadingVm {
    ReadingVm::new(label, value, unit)
}

/// The result's rows, in the flow outcome's shape (label, value, unit).
pub(crate) fn inspection_rows(report: &InspectionReport) -> Vec<ReadingVm> {
    match report.result {
        InspectionResult::Line { angle, straightness, .. } => {
            vec![
                row("Straightness", crate::format::measurement(straightness), "mm"),
                row("Angle", crate::format::degrees_signed(angle), "°"),
            ]
        }
        InspectionResult::Rectangle { size, nominal, centre, squareness } => {
            let deviation = |axis: usize| format!(" ({:+.3})", size[axis] - nominal[axis]);
            let mut rows = vec![
                row("Size X", format!("{}{}", crate::format::measurement(size[0]), deviation(0)), "mm"),
                row("Size Y", format!("{}{}", crate::format::measurement(size[1]), deviation(1)), "mm"),
                row(
                    "Centre",
                    format!(
                        "X {} Y {}",
                        crate::format::measurement(centre[0]),
                        crate::format::measurement(centre[1])
                    ),
                    "mm",
                ),
            ];
            if let Some(squareness) = squareness {
                rows.push(row("Squareness", crate::format::degrees_signed(squareness), "°"));
            }
            rows
        }
    }
}

/// Pass or Fail within the tolerance ("Pass · ±0.050 mm"); None without a tolerance.
pub(crate) fn inspection_badge(report: &InspectionReport) -> Option<BadgeVm> {
    let (tolerance, pass) = (report.tolerance?, report.pass?);
    let (verdict, tone) = match pass {
        true => ("Pass", Tone::Secondary),
        false => ("Fail", Tone::Destructive),
    };
    Some(BadgeVm::new(format!("{verdict} · ±{} mm", crate::format::measurement(tolerance)), tone))
}
