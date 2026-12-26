//! Review of a height map read after probing: its statistics, outliers and
//! fitted plane, and the rules a map needs to be relied on and to be called flat.

use std::cmp::Ordering;
use std::collections::HashSet;

use openspindle_machine_contract::height_map::HeightMap;
use openspindle_rules::{ReportedSeverity, RuleRun, RuleText, run_rules};
use serde::{Deserialize, Serialize};

use crate::primitives::plural;
use crate::rules::stages::{HeightMapStage, HeightMapSubject, StageRule};
use openspindle_nc::numbers::fixed;
use openspindle_nc::numbers::{nan_max, nan_min};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSize {
    pub columns: u32,
    pub rows: u32,
}

/// Zero-based indices into `HeightMap.heights[row][column]`, in the device's reported order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridPosition {
    pub row: usize,
    pub column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightSample {
    pub row: usize,
    pub column: usize,
    pub height: f64,
}

impl HeightSample {
    fn position(&self) -> GridPosition {
        GridPosition { row: self.row, column: self.column }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightStatistics {
    /// Measured (non-null) samples.
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub median: f64,
    /// max − min
    pub range: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightOutlier {
    pub row: usize,
    pub column: usize,
    pub height: f64,
    /// Distance from the fitted surface, relative to the median distance, in mm.
    pub deviation: f64,
    /// Modified z-score 0.6745 · deviation / MAD; None when the MAD is zero.
    pub score: Option<f64>,
}

/// The least-squares plane through the measured samples, outliers excluded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SurfaceFit {
    /// Height change of the plane across the samples: the tilt that compensation follows.
    pub tilt: f64,
    /// Peak-to-valley deviation of the samples from the plane.
    pub flatness: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlatnessVerdict {
    Flat,
    Uneven,
    Unreliable,
}

/// A finding of the review: a height-map rule's failure, coded by its id, or `height-map/flat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatnessReason {
    pub code: String,
    pub message: String,
}

/// How many samples a map has, measured and missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleCounts {
    pub total: usize,
    pub valid: usize,
    pub missing: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeightMapAnalysis {
    /// Grid size reported by the device.
    pub size: GridSize,
    /// Grid size the operation probed, when known.
    pub expected: Option<GridSize>,
    /// False when the device grid differs from the expected size; None without an expectation.
    pub size_matches: Option<bool>,
    pub samples: SampleCounts,
    pub missing_positions: Vec<GridPosition>,
    /// None when no sample was measured.
    pub statistics: Option<HeightStatistics>,
    pub outliers: Vec<HeightOutlier>,
    /// None when no sample was measured.
    pub surface: Option<SurfaceFit>,
    /// Unreliable when samples are missing or stand out, or the grid differs from the probe.
    pub verdict: FlatnessVerdict,
    /// Every finding behind the verdict, most severe first.
    pub reasons: Vec<FlatnessReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeightMapThresholds {
    /// Modified z-score (Iglewicz and Hoaglin) beyond which a sample is an outlier.
    pub outlier_score: f64,
    /// Deviations up to this are probe noise, never outliers, in mm.
    pub outlier_floor: f64,
    /// Largest peak-to-valley deviation from the plane still called flat, in mm.
    pub flatness_tolerance: f64,
}

pub const HEIGHT_MAP_THRESHOLDS: HeightMapThresholds =
    HeightMapThresholds { outlier_score: 3.5, outlier_floor: 0.02, flatness_tolerance: 0.1 };

/// Thresholds other than `HEIGHT_MAP_THRESHOLDS`, and the grid size the operation probed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HeightMapAnalysisOptions {
    pub outlier_score: Option<f64>,
    pub outlier_floor: Option<f64>,
    pub flatness_tolerance: Option<f64>,
    pub expected: Option<GridSize>,
}

/// Fewer samples give no meaningful median deviation.
const MIN_OUTLIER_SAMPLES: usize = 5;
const LISTED_OUTLIERS: usize = 5;

/// Signed relative height in mm, as the firmware reports it.
pub fn format_height(value: f64) -> String {
    format!("{}{}", if value > 0.0 { "+" } else { "" }, fixed(value, 4))
}

/// Unsigned height difference in mm.
pub fn format_span(value: f64) -> String {
    fixed(value, 4)
}

/// The middle value, the mean of the two middle ones for an even count.
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let middle = sorted.len() / 2;
    let at = |index: usize| sorted.get(index).copied().unwrap_or(f64::NAN);
    if sorted.len() % 2 == 1 { at(middle) } else { (at(middle.wrapping_sub(1)) + at(middle)) / 2.0 }
}

fn measured_samples(heights: &[Vec<Option<f64>>]) -> Vec<HeightSample> {
    heights
        .iter()
        .enumerate()
        .flat_map(|(row, values)| {
            values
                .iter()
                .enumerate()
                .filter_map(move |(column, height)| height.map(|height| HeightSample { row, column, height }))
        })
        .collect()
}

fn statistics_of(values: &[f64]) -> Option<HeightStatistics> {
    if values.is_empty() {
        return None;
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0;
    for &value in values {
        min = nan_min(min, value);
        max = nan_max(max, value);
        sum += value;
    }
    Some(HeightStatistics {
        count: values.len(),
        min,
        max,
        mean: sum / values.len() as f64,
        median: median(values),
        range: max - min,
    })
}

/// Summary of the measured heights; None when nothing was measured.
pub fn height_statistics(heights: &[Vec<Option<f64>>]) -> Option<HeightStatistics> {
    let values: Vec<f64> = measured_samples(heights).iter().map(|sample| sample.height).collect();
    statistics_of(&values)
}

/// Slopes per column and per row; collinear samples fit along the axis that varies.
fn plane_slopes(
    column_squares: f64,
    row_squares: f64,
    column_row: f64,
    column_height: f64,
    row_height: f64,
) -> [f64; 2] {
    let determinant = column_squares * row_squares - column_row * column_row;
    if determinant > 1e-9 * column_squares * row_squares {
        return [
            (column_height * row_squares - row_height * column_row) / determinant,
            (row_height * column_squares - column_height * column_row) / determinant,
        ];
    }
    if column_squares > 0.0 {
        return [column_height / column_squares, 0.0];
    }
    if row_squares > 0.0 {
        return [0.0, row_height / row_squares];
    }
    [0.0, 0.0]
}

/// A plane over grid indices.
struct Plane {
    column: f64,
    row: f64,
    height: f64,
    per_column: f64,
    per_row: f64,
}

impl Plane {
    fn at(&self, position: GridPosition) -> f64 {
        self.height
            + self.per_column * (position.column as f64 - self.column)
            + self.per_row * (position.row as f64 - self.row)
    }
}

/// Least-squares plane over grid indices. Grid samples are evenly spaced, so it is the same
/// plane in millimetres and its residuals do not depend on the spacing.
fn fit_plane(samples: &[HeightSample]) -> Plane {
    let count = samples.len() as f64;
    let (mut column, mut row, mut height) = (0.0, 0.0, 0.0);
    for sample in samples {
        column += sample.column as f64 / count;
        row += sample.row as f64 / count;
        height += sample.height / count;
    }
    let mut column_squares = 0.0;
    let mut row_squares = 0.0;
    let mut column_row = 0.0;
    let mut column_height = 0.0;
    let mut row_height = 0.0;
    for sample in samples {
        let c = sample.column as f64 - column;
        let r = sample.row as f64 - row;
        let h = sample.height - height;
        column_squares += c * c;
        row_squares += r * r;
        column_row += c * r;
        column_height += c * h;
        row_height += r * h;
    }
    let [per_column, per_row] =
        plane_slopes(column_squares, row_squares, column_row, column_height, row_height);
    Plane { column, row, height, per_column, per_row }
}

/// Robust outliers: distances from the least-squares plane scored against their median absolute
/// deviation, so a tilted bed does not hide a spike. Small deviations stay probe noise.
fn find_outliers(samples: &[HeightSample], thresholds: &HeightMapThresholds) -> Vec<HeightOutlier> {
    if samples.len() < MIN_OUTLIER_SAMPLES {
        return vec![];
    }
    let plane = fit_plane(samples);
    let residuals: Vec<f64> =
        samples.iter().map(|sample| sample.height - plane.at(sample.position())).collect();
    let center = median(&residuals);
    let deviations: Vec<f64> = residuals.iter().map(|residual| (residual - center).abs()).collect();
    let mad = median(&deviations);
    samples
        .iter()
        .zip(&residuals)
        .filter_map(|(sample, residual)| {
            let deviation = residual - center;
            let score = if mad > 0.0 { Some((0.6745 * deviation) / mad) } else { None };
            let outlier = deviation.abs() > thresholds.outlier_floor
                && score.is_none_or(|score| score.abs() > thresholds.outlier_score);
            outlier.then_some(HeightOutlier {
                row: sample.row,
                column: sample.column,
                height: sample.height,
                deviation,
                score,
            })
        })
        .collect()
}

fn surface_fit(samples: &[HeightSample]) -> Option<SurfaceFit> {
    if samples.is_empty() {
        return None;
    }
    let plane = fit_plane(samples);
    let fitted: Vec<f64> = samples.iter().map(|sample| plane.at(sample.position())).collect();
    let residuals: Vec<f64> = samples.iter().zip(&fitted).map(|(sample, fit)| sample.height - fit).collect();
    let spread = |values: &[f64]| {
        values.iter().fold(f64::NEG_INFINITY, |max, value| nan_max(max, *value))
            - values.iter().fold(f64::INFINITY, |min, value| nan_min(min, *value))
    };
    Some(SurfaceFit { tilt: spread(&fitted), flatness: spread(&residuals) })
}

/// One-based, as the review panel labels rows and columns.
fn position_text(row: usize, column: usize) -> String {
    format!("row {}, column {}", row + 1, column + 1)
}

fn outlier_message(outliers: &[HeightOutlier]) -> String {
    let listed: Vec<String> = outliers
        .iter()
        .take(LISTED_OUTLIERS)
        .map(|outlier| {
            format!(
                "{} ({} mm)",
                position_text(outlier.row, outlier.column),
                format_height(outlier.deviation)
            )
        })
        .collect();
    let more = outliers.len() - listed.len();
    format!(
        "{} {} out from the surface: {}{}.",
        plural(outliers.len(), "point"),
        if outliers.len() == 1 { "stands" } else { "stand" },
        listed.join("; "),
        if more > 0 { format!("; and {more} more") } else { String::new() }
    )
}

const UNEVEN: &str = "height-map/uneven";

/// What a height map needs to be relied on, and to be called flat: an error makes the map
/// unreliable, a warning qualifies it.
pub fn height_map_rules() -> Vec<StageRule<HeightMapStage>> {
    vec![
        StageRule::<HeightMapStage>::error(
            "height-map/no-samples",
            "Heights Measured",
            "The machine reports measured heights; without any, there is no surface to follow.",
            |subject, _| subject.measured > 0,
            |_| RuleText::problem("The machine reported no measured heights."),
        ),
        StageRule::<HeightMapStage>::error(
            "height-map/size-mismatch",
            "Grid Size",
            "The machine's grid is the one the operation probes; another may be from another probe.",
            |subject, _| subject.expected.is_none_or(|expected| expected == subject.size),
            |failure| {
                let HeightMapSubject { size, expected, .. } = failure.first;
                let probed = expected.unwrap_or(*size);
                RuleText::problem(format!(
                    "The machine reports a {} × {} grid, but this operation probes {} × {}. The map may be from another probe.",
                    size.columns, size.rows, probed.columns, probed.rows
                ))
            },
        ),
        StageRule::<HeightMapStage>::error(
            "height-map/missing-samples",
            "Every Point Measured",
            "Every point of the grid has a measured height.",
            |subject, _| subject.measured == 0 || subject.missing == 0,
            |failure| {
                let HeightMapSubject { missing, total, .. } = failure.first;
                RuleText::problem(format!(
                    "{missing} of {} {} no measured height.",
                    plural(*total, "point"),
                    if *missing == 1 { "has" } else { "have" }
                ))
            },
        ),
        StageRule::<HeightMapStage>::error(
            "height-map/outliers",
            "No Outliers",
            "No height stands out from the fitted surface by more than probe noise.",
            |subject, _| subject.outliers.is_empty(),
            |failure| RuleText::problem(outlier_message(&failure.first.outliers)),
        ),
        StageRule::<HeightMapStage>::warning(
            "height-map/tilted",
            "Level Surface",
            "The surface tilts across the grid by no more than the flatness tolerance; compensation follows a larger tilt.",
            |subject, _| subject.surface.is_none_or(|surface| surface.tilt <= subject.tolerance),
            |failure| {
                RuleText::problem(format!(
                    "The surface is tilted by {} mm across the grid; compensation follows it.",
                    format_span(failure.first.surface.map_or(0.0, |surface| surface.tilt))
                ))
            },
        ),
        StageRule::<HeightMapStage>::warning(
            UNEVEN,
            "Flat surface",
            "The heights deviate from a plane by no more than the flatness tolerance.",
            |subject, _| subject.surface.is_none_or(|surface| surface.flatness <= subject.tolerance),
            |failure| {
                RuleText::problem(format!(
                    "Peak-to-valley deviation from a plane is {} mm, more than {} mm. Check that the stock lies flat.",
                    format_span(failure.first.surface.map_or(0.0, |surface| surface.flatness)),
                    format_span(failure.first.tolerance)
                ))
            },
        ),
    ]
}

/// Review of a height map read after probing (M375.1), as a view of its rules: their failures in
/// list order, then that the surface is flat where it has one and it is not uneven. Heights are
/// relative, never machine Z.
pub fn analyze_height_map(map: &HeightMap, options: &HeightMapAnalysisOptions) -> HeightMapAnalysis {
    let thresholds = HeightMapThresholds {
        outlier_score: options.outlier_score.unwrap_or(HEIGHT_MAP_THRESHOLDS.outlier_score),
        outlier_floor: options.outlier_floor.unwrap_or(HEIGHT_MAP_THRESHOLDS.outlier_floor),
        flatness_tolerance: options.flatness_tolerance.unwrap_or(HEIGHT_MAP_THRESHOLDS.flatness_tolerance),
    };
    let size = GridSize { columns: map.columns, rows: map.rows };
    let expected = options.expected;
    let size_matches = expected.map(|expected| expected == size);
    let measured = measured_samples(&map.heights);
    let missing_positions: Vec<GridPosition> = map
        .heights
        .iter()
        .enumerate()
        .flat_map(|(row, values)| {
            values
                .iter()
                .enumerate()
                .filter(|(_, height)| height.is_none())
                .map(move |(column, _)| GridPosition { row, column })
        })
        .collect();
    let total = size.columns as usize * size.rows as usize;
    let outliers = find_outliers(&measured, &thresholds);
    let outlying: HashSet<GridPosition> =
        outliers.iter().map(|outlier| GridPosition { row: outlier.row, column: outlier.column }).collect();
    let kept: Vec<HeightSample> =
        measured.iter().filter(|sample| !outlying.contains(&sample.position())).copied().collect();
    let surface = surface_fit(&kept);
    let tolerance = thresholds.flatness_tolerance;
    let subject = HeightMapSubject {
        size,
        expected,
        total,
        measured: measured.len(),
        missing: missing_positions.len(),
        outliers: outliers.clone(),
        surface,
        tolerance,
    };
    let rules = height_map_rules();
    let failures = run_rules(&rules, [&subject], &RuleRun::default());
    let mut reasons: Vec<FlatnessReason> = failures
        .iter()
        .map(|failure| FlatnessReason {
            code: failure.rule.id().to_owned(),
            message: failure.explain().problem,
        })
        .collect();
    let uneven = failures.iter().any(|failure| failure.rule.id() == UNEVEN);
    if let Some(surface) = surface
        && !uneven
    {
        reasons.push(FlatnessReason {
            code: "height-map/flat".to_owned(),
            message: format!(
                "Peak-to-valley deviation from a plane is {} mm, within {} mm.",
                format_span(surface.flatness),
                format_span(tolerance)
            ),
        });
    }
    let unreliable = surface.is_none()
        || failures.iter().any(|failure| failure.failure.severity == ReportedSeverity::Error);
    let verdict = if unreliable {
        FlatnessVerdict::Unreliable
    } else if uneven {
        FlatnessVerdict::Uneven
    } else {
        FlatnessVerdict::Flat
    };
    let heights: Vec<f64> = measured.iter().map(|sample| sample.height).collect();
    HeightMapAnalysis {
        size,
        expected,
        size_matches,
        samples: SampleCounts { total, valid: measured.len(), missing: missing_positions.len() },
        missing_positions,
        statistics: statistics_of(&heights),
        outliers,
        surface,
        verdict,
        reasons,
    }
}
