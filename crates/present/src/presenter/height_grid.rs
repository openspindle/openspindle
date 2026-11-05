//! A height map's colour-coded grid, for the Measured
//! heights dialog, the height map review and, compact, a stage card: one tint scale, one corner
//! label, one legend and one decimals rule.

use crate::format::millimetres_trimmed;
use crate::vm::{HeightCellVm, HeightGridVm, HeightRowVm, HeightTint};

/// The grid of `heights` (rows of `columns`, in the device's order), its axes by offset from the
/// grid start when known, `outliers` (row, column) marked. Compact, for a card: axis labels to a
/// tenth and heights to hundredths (`compact`).
pub(super) fn height_grid(
    heights: &[Vec<Option<f64>>],
    axes: Option<(&[f64], &[f64])>,
    columns: u32,
    rows: u32,
    compact: bool,
    outliers: &[(usize, usize)],
) -> HeightGridVm {
    let measured = heights.iter().flatten().flatten().copied();
    let (count, scale) =
        measured.fold((0usize, 0.0001_f64), |(count, scale), value| (count + 1, scale.max(value.abs())));
    let axis_label = |value: Option<&f64>| match (value, compact) {
        (None, _) => String::new(),
        (Some(value), true) => millimetres_trimmed((value * 10.0).round() / 10.0),
        (Some(value), false) => millimetres_trimmed(*value),
    };
    let column_label = |column: usize| match axes {
        Some((x, _)) => axis_label(x.get(column)),
        None => (column + 1).to_string(),
    };
    let row_label = |row: usize| match axes {
        Some((_, y)) => axis_label(y.get(row)),
        None => (row + 1).to_string(),
    };
    let position = |row: usize, column: usize| match axes {
        Some((x, y)) => {
            let at = |values: &[f64], index: usize| {
                values.get(index).map_or(String::new(), |v| millimetres_trimmed(*v))
            };
            format!("X {} · Y {} mm", at(x, column), at(y, row))
        }
        None => format!("Row {} · Column {}", row + 1, column + 1),
    };
    let cell = |row: usize, column: usize, height: Option<f64>| {
        let outlier = outliers.contains(&(row, column));
        let text = height.map_or_else(String::new, |height| height_text(height, compact));
        let value = match height {
            Some(_) => format!("{text} mm"),
            None => "Unmeasured".to_owned(),
        };
        let note = match outlier {
            true => " · Outlier",
            false => "",
        };
        HeightCellVm {
            tooltip: format!("{}: {value}{note}", position(row, column)),
            text,
            tint: tint(height, scale),
            outlier,
        }
    };
    HeightGridVm {
        compact,
        caption: "Relative height · mm",
        axes: match axes {
            Some(_) => "X / Y offsets from grid start · mm",
            None => "Row / column indices · spacing unavailable",
        },
        corner: match axes {
            Some(_) => "Y / X",
            None => "Row / Col",
        },
        columns: (0..columns as usize).map(column_label).collect(),
        rows: heights
            .iter()
            .enumerate()
            .map(|(row, values)| HeightRowVm {
                label: row_label(row),
                cells: values.iter().enumerate().map(|(column, height)| cell(row, column, *height)).collect(),
            })
            .collect(),
        legend: match outliers.is_empty() {
            true => "Blue − · Orange +".to_owned(),
            false => "Blue − · Orange + · Red: outlier".to_owned(),
        },
        measured: format!("{count} / {} measured", u64::from(columns) * u64::from(rows)),
    }
}

/// A height as a cell shows it: to hundredths, signed above zero, in a compact grid ("+0.02");
/// else as the firmware reports it ("+0.1247", `formatHeight`).
fn height_text(height: f64, compact: bool) -> String {
    match compact {
        true => {
            let sign = match height > 0.0 {
                true => "+",
                false => "",
            };
            format!("{sign}{height:.2}")
        }
        false => crate::format::height(height),
    }
}

/// Blue below zero, amber above, 0–4 by the height against the map's largest.
fn tint(height: Option<f64>, scale: f64) -> HeightTint {
    let Some(height) = height else { return HeightTint::Unmeasured };
    // At most 4, and not negative: the cast cannot wrap.
    let intensity = ((4.0 * height.abs()) / scale).round().clamp(0.0, 4.0) as u8;
    match height < 0.0 {
        true => HeightTint::Below(intensity),
        false => HeightTint::Above(intensity),
    }
}
