//! Numbers as the app shows them.

/// An axis' letter ("X"), as every label, readout and field names it.
pub const fn axis_letter(axis: openspindle_ports::Axis) -> &'static str {
    match axis {
        openspindle_ports::Axis::X => "X",
        openspindle_ports::Axis::Y => "Y",
        openspindle_ports::Axis::Z => "Z",
    }
}

/// A count in words, singular for one: "1 fixture", "3 fixtures". Every pluralised count is
/// this one.
pub fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// `value` with `digits` decimals and English thousands grouping ("1,234.5"); a missing or
/// non-finite value is blank (`numberText`).
pub fn number_text(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(v) if v.is_finite() => grouped(v, digits),
        _ => String::new(),
    }
}

/// Millimetres (or degrees) as a measurement field shows them: exactly three decimals, no
/// grouping ("12.000").
pub fn measurement(value: f64) -> String {
    match value.is_finite() {
        true => match format!("{value:.3}") {
            // A value that rounds to zero shows without its sign.
            text if text == "-0.000" => "0.000".to_owned(),
            text => text,
        },
        false => String::new(),
    }
}

/// A box's width × depth × height in millimetres, each trimmed ("70 × 2.4 × 57 mm"): how a
/// model and a stock show their size.
pub fn size_text(size: [f64; 3]) -> String {
    format!("{} mm", size.map(millimetres_trimmed).join(" × "))
}

/// Millimetres to three decimals at most, without trailing zeros or −0 ("12.5", "0"), as a
/// tool's diameter or a stage's fact reads (`formatMillimetres`).
pub fn millimetres_trimmed(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let text = format!("{value:.3}");
    match text.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".to_owned(),
        text => text.to_owned(),
    }
}

/// Degrees to three decimals, signed, without −0 ("+0.012").
pub fn degrees_signed(value: f64) -> String {
    match format!("{value:+.3}") {
        text if text == "-0.000" => "+0.000".to_owned(),
        text => text,
    }
}

/// A relative height as the firmware reports it, signed when above zero: "+0.1247"
/// (`formatHeight`).
pub fn height(value: f64) -> String {
    let sign = match value > 0.0 {
        true => "+",
        false => "",
    };
    format!("{sign}{value:.4}")
}

/// A height difference, unsigned: "0.1247" (`formatSpan`).
pub fn height_span(value: f64) -> String {
    format!("{value:.4}")
}

/// The tool in the spindle: "T3", "None" for none, blank when unknown (`toolText`).
pub fn tool_text(tool: Option<i32>) -> String {
    match tool {
        None => String::new(),
        Some(t) if t < 0 => "None".to_owned(),
        Some(t) => format!("T{t}"),
    }
}

/// A duration as job details show it: "42 s", "3 min 7 s", "1 h 12 min" (`formatDuration`).
pub fn duration_text(seconds: f64) -> String {
    let total = whole_seconds(seconds);
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    match total {
        t if t < 60 => format!("{s} s"),
        t if t < 3600 => format!("{m} min {s} s"),
        _ => format!("{h} h {m} min"),
    }
}

/// A clock reading: "m:ss" under an hour, "h:mm h" from an hour on (`clockText`).
pub fn clock_text(seconds: f64) -> String {
    let total = whole_seconds(seconds);
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    match total {
        t if t < 3600 => format!("{}:{s:02}", total / 60),
        _ => format!("{h}:{m:02} h"),
    }
}

/// The local time of day of a machine timestamp (milliseconds since the Unix epoch, rounded; not
/// finite or before it is the epoch), as `toLocaleTimeString` shows it: "6:05:28 PM".
pub fn time_of_day(millis: f64) -> String {
    use chrono::TimeZone;
    // `as` saturates.
    let millis = if millis.is_finite() && millis > 0.0 { millis.round() as i64 } else { 0 };
    match chrono::Local.timestamp_millis_opt(millis).earliest() {
        Some(at) => at.format("%-I:%M:%S %p").to_string(),
        None => String::new(),
    }
}

/// A percentage as an integer ("42%").
pub fn percent_text(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{}%", grouped(v, 0)),
        _ => String::new(),
    }
}

fn whole_seconds(seconds: f64) -> u64 {
    match seconds.is_finite() && seconds > 0.0 {
        // Rounded and non-negative, so the cast neither wraps nor truncates meaningfully.
        true => seconds.round() as u64,
        false => 0,
    }
}

fn grouped(value: f64, digits: usize) -> String {
    let text = format!("{:.*}", digits, value);
    let (sign, unsigned) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.as_str()),
    };
    let (int, frac) = match unsigned.split_once('.') {
        Some((int, frac)) => (int, Some(frac)),
        None => (unsigned, None),
    };
    let mut out = String::with_capacity(text.len() + int.len() / 3);
    // "-0" and "-0.00" show without their sign, as toLocaleString does.
    let zero = int.bytes().all(|b| b == b'0') && frac.is_none_or(|f| f.bytes().all(|b| b == b'0'));
    if !zero {
        out.push_str(sign);
    }
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}
