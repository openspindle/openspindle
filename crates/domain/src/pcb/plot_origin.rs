//! The origin a PCB file was plotted from, and where its coordinates lie.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::excellon::{file_lines, has_header, line_code};
use super::operation_data::PCBOperationData;
use openspindle_nc::numbers::{parse_number, trim_space};

const MM_PER_INCH: f64 = 25.4;

/// The origin a PCB file was plotted from, as far as the file tells.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotOrigin {
    /// Plotted from KiCad's page origin (`%TF.SameCoordinates,Original*%`) rather than the
    /// drill/place file origin, whose position KiCad writes there instead (`PX…PY…`).
    pub page_origin: bool,
    /// The least and most X and Y of its coordinates, mm; None where it has none it can read.
    pub min: Option<[f64; 2]>,
    pub max: Option<[f64; 2]>,
}

static FORMAT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"%FSLAX[0-9]([0-9])Y[0-9]([0-9])\*%").ok());
static EXTENDED: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"%[^%]*%").ok());
static GERBER_X: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"X(-?[0-9]+)").ok());
static GERBER_Y: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"Y(-?[0-9]+)").ok());
static INCH: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?imR)^\s*INCH").ok());
static EXCELLON_X: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"X(-?[0-9]*\.[0-9]+)").ok());
static EXCELLON_Y: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"Y(-?[0-9]*\.[0-9]+)").ok());

/// The first capture of a pattern's first match.
fn first_capture<'t>(pattern: &Option<Regex>, text: &'t str) -> Option<&'t str> {
    Some(pattern.as_ref()?.captures(text)?.get(1)?.as_str())
}

/// The first captures of all of a pattern's matches.
fn all_captures<'t>(pattern: &'t Option<Regex>, text: &'t str) -> impl Iterator<Item = &'t str> + 't {
    pattern
        .iter()
        .flat_map(move |pattern| pattern.captures_iter(text))
        .filter_map(|captures| captures.get(1).map(|value| value.as_str()))
}

/// Bounds of X and Y values, which a file may give apart (a coordinate it leaves out stays).
fn bounds(xs: &[f64], ys: &[f64]) -> (Option<[f64; 2]>, Option<[f64; 2]>) {
    if xs.is_empty() || ys.is_empty() {
        return (None, None);
    }
    let range = |values: &[f64]| {
        values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), value| {
            (least.min(*value), most.max(*value))
        })
    };
    let (x, y) = (range(xs), range(ys));
    (Some([x.0, y.0]), Some([x.1, y.1]))
}

/// A Gerber file's plot origin and extent: its coordinates are integers with the decimals its
/// format statement (`%FSLAX46Y46*%`) gives, in its unit (`%MOMM*%` or `%MOIN*%`). Only
/// absolute coordinates with leading zeros omitted are read, as KiCad writes them; extended
/// commands (`%…%`), such as aperture definitions, hold no coordinates.
fn gerber_origin(content: &str) -> PlotOrigin {
    let page_origin = content.contains("%TF.SameCoordinates,Original*%");
    let Some(format) = FORMAT.as_ref().and_then(|format| format.captures(content)) else {
        return PlotOrigin { page_origin, min: None, max: None };
    };
    let unit = if content.contains("%MOIN*%") { MM_PER_INCH } else { 1.0 };
    let scale = |group: usize| {
        let decimals = format.get(group).map_or(0, |digit| digit.as_str().parse::<i32>().unwrap_or(0));
        unit / 10f64.powi(decimals)
    };
    let (x_scale, y_scale) = (scale(1), scale(2));
    let mut xs = vec![];
    let mut ys = vec![];
    let stripped = match &*EXTENDED {
        Some(extended) => extended.replace_all(content, ""),
        None => content.into(),
    };
    for block in stripped.split('*') {
        let code = trim_space(block);
        if code.is_empty() || code.starts_with("G04") {
            continue;
        }
        if let Some(x) = first_capture(&GERBER_X, code) {
            xs.push(parse_number(x) * x_scale);
        }
        if let Some(y) = first_capture(&GERBER_Y, code) {
            ys.push(parse_number(y) * y_scale);
        }
    }
    let (min, max) = bounds(&xs, &ys);
    PlotOrigin { page_origin, min, max }
}

/// An Excellon drill file's extent: its decimal coordinates after its header, in its unit
/// (`METRIC` or `INCH`). Drill files do not say which origin they were plotted from, and
/// coordinates without a decimal point need a format they may not give: those are not read.
fn excellon_origin(content: &str) -> PlotOrigin {
    let unit = if INCH.as_ref().is_some_and(|inch| inch.is_match(content)) { MM_PER_INCH } else { 1.0 };
    let mut xs = vec![];
    let mut ys = vec![];
    let mut body = !has_header(content);
    for line in file_lines(content) {
        let code = line_code(line);
        if !body && (code == "%" || code == "M95") {
            body = true;
        }
        if !body {
            continue;
        }
        xs.extend(all_captures(&EXCELLON_X, &code).map(|value| parse_number(value) * unit));
        ys.extend(all_captures(&EXCELLON_Y, &code).map(|value| parse_number(value) * unit));
    }
    let (min, max) = bounds(&xs, &ys);
    PlotOrigin { page_origin: false, min, max }
}

/// The origin a PCB operation's file was plotted from, and where its coordinates lie. (Each call reads the file.)
pub fn plot_origin(data: &PCBOperationData) -> PlotOrigin {
    let file = &data.file;
    if file.role == "drill" { excellon_origin(&file.content) } else { gerber_origin(&file.content) }
}
