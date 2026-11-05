//! The Z1's height map: the table CartGridStrategy::print_bed_level prints, read
//! into the contract's `HeightMap`.

use openspindle_machine_contract::height_map::{
    HEIGHT_MAP_AXIS_SAMPLES, HEIGHT_MAP_RESPONSE_BYTES, HeightMap,
};
use openspindle_machine_contract::primitives::COORDINATE_LIMIT;
use openspindle_nc::numbers::sign;

/// The length of the ASCII digits `text` starts with.
fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// The length of the number `text` starts with, `[+-]?(?:\d+(?:\.\d*)?|\.\d+)`; 0 without one.
pub(crate) fn number_length(text: &[u8]) -> usize {
    let sign = usize::from(matches!(text.first(), Some(b'+' | b'-')));
    let rest = text.get(sign..).unwrap_or_default();
    let whole = digits(rest);
    let after = rest.get(whole..).unwrap_or_default();
    let length = match after.first() {
        Some(b'.') => {
            let fraction = digits(after.get(1..).unwrap_or_default());
            if whole == 0 && fraction == 0 {
                return 0;
            }
            whole + 1 + fraction
        }
        _ if whole > 0 => whole,
        _ => return 0,
    };
    sign + length
}

/// Whether `token` is a whole number, `^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$` (any case).
fn is_number(token: &str) -> bool {
    let bytes = token.as_bytes();
    let length = number_length(bytes);
    if length == 0 {
        return false;
    }
    let exponent = bytes.get(length..).unwrap_or_default();
    let Some(rest) = exponent.strip_prefix(b"e").or_else(|| exponent.strip_prefix(b"E")) else {
        return exponent.is_empty();
    };
    let rest = rest.strip_prefix(b"+").or_else(|| rest.strip_prefix(b"-")).unwrap_or(rest);
    !rest.is_empty() && digits(rest) == rest.len()
}

/// print_bed_level's divider between its rows and its X axis, `^(?:-----\+-----)+$`.
pub(crate) fn is_divider(line: &str) -> bool {
    !line.is_empty()
        && line.len().is_multiple_of(11)
        && line.as_bytes().chunks(11).all(|chunk| chunk == b"-----+-----")
}

fn number(token: &str) -> Result<f64, String> {
    let value = if is_number(token) { token.parse().unwrap_or(f64::NAN) } else { f64::NAN };
    if !value.is_finite() || value.abs() > COORDINATE_LIMIT {
        return Err("Height map contains an invalid numeric value.".into());
    }
    Ok(value)
}

/// Whether `token` is an unavailable sample, `^[+-]?nan$` (any case).
fn is_nan(token: &str) -> bool {
    token.strip_prefix(['+', '-']).unwrap_or(token).eq_ignore_ascii_case("nan")
}

fn row_too_large() -> String {
    "Height map row exceeds the supported grid size.".into()
}

fn samples(text: &str) -> Result<Vec<Option<f64>>, String> {
    let text = text.trim();
    if text.is_empty() || text.split_whitespace().count() > HEIGHT_MAP_AXIS_SAMPLES as usize {
        return Err(row_too_large());
    }
    text.split_whitespace()
        .map(|token| if is_nan(token) { Ok(None) } else { number(token).map(Some) })
        .collect()
}

/// An axis's coordinates, which all go one way.
fn axis(values: Vec<Option<f64>>) -> Result<Vec<f64>, String> {
    let axis: Vec<f64> = values
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| "Height map axes contain unavailable coordinates.".to_owned())?;
    if let [first, second, ..] = axis[..] {
        let direction = sign(second - first) as i8;
        let turns = |pair: &[f64]| matches!(pair, [before, after] if sign(after - before) as i8 != direction);
        if direction == 0 || axis.windows(2).any(turns) {
            return Err("Height map axis coordinates are not ordered.".into());
        }
    }
    Ok(axis)
}

fn coordinates(text: &str) -> Result<Vec<f64>, String> {
    axis(samples(text)?)
}

/// The complete, acknowledgement-terminated CartGridStrategy::print_bed_level response.
pub fn parse_makera_height_map(raw: &str, received_at: f64, device_id: &str) -> Result<HeightMap, String> {
    if raw.len() > HEIGHT_MAP_RESPONSE_BYTES
        || raw.bytes().any(|byte| !matches!(byte, 9 | 10 | 13) && !(32..=126).contains(&byte))
    {
        return Err("Height map response exceeded its limit or contains invalid text.".into());
    }
    let mut lines: Vec<&str> = raw.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect();
    if lines.pop() != Some("ok") {
        return Err("Height map response is incomplete; its acknowledgement is missing.".into());
    }
    let Some(first) = lines.first() else {
        return Err(
            "The machine did not return a height map. Rectangular grid probing may be unavailable.".into()
        );
    };
    let mut x_coordinates = None;
    let mut y_coordinates = None;
    let heights = if first.contains('|') {
        let divider = lines.iter().position(|line| is_divider(line));
        let Some(divider) = divider.filter(|divider| *divider >= 1 && *divider + 2 == lines.len()) else {
            return Err("Height map axes or rows are incomplete.".into());
        };
        let mut ys = Vec::with_capacity(divider);
        let mut heights = Vec::with_capacity(divider);
        for line in lines.iter().take(divider) {
            let mut parts = line.split('|');
            let (Some(y), Some(row), None) = (parts.next(), parts.next(), parts.next()) else {
                return Err("Height map row is malformed.".into());
            };
            ys.push(number(y.trim())?);
            heights.push(samples(row)?);
        }
        let divider_line = lines.get(divider).copied().unwrap_or_default();
        let x = coordinates(lines.get(divider + 1).copied().unwrap_or_default())?;
        if ys.len() > HEIGHT_MAP_AXIS_SAMPLES as usize {
            return Err(row_too_large());
        }
        // Negative zero is written as 0.
        let y = axis(ys.into_iter().map(|y| Some(y + 0.0)).collect())?;
        if divider_line.len() != x.len() * 11 {
            return Err("Height map axis divider does not match its columns.".into());
        }
        x_coordinates = Some(x);
        y_coordinates = Some(y);
        heights
    } else {
        lines.iter().map(|line| samples(line)).collect::<Result<_, _>>()?
    };
    let size = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    let map = HeightMap {
        columns: size(heights.first().map_or(0, Vec::len)),
        rows: size(heights.len()),
        heights,
        x_coordinates,
        y_coordinates,
        raw: raw.to_owned(),
        received_at,
        device_id: device_id.to_owned(),
    };
    if !map.is_consistent() {
        return Err("Height map dimensions are inconsistent or exceed the supported grid size.".into());
    }
    Ok(map)
}
