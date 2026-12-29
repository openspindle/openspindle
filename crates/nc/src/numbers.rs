//! Numbers as NC words, saved files and the app's text write and read them, so every number
//! reads the same wherever it is written: the shortest digits that read back, fixed decimals
//! with ties away from zero, text read as a number, grouped thousands, and millimetres rounded
//! as NC carries them; and the rounding, extremes, sign and length the geometry takes.

use crate::block::is_space;

/// `text` without the Unicode whitespace and byte order marks around it.
pub fn trim_space(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// A number as text: the shortest digits that read back, without exponent from 1e-6 to below
/// 1e21 and with one (`1e+21`, `1.5e-7`) outside; zero without a sign, and `NaN`, `Infinity`
/// and `-Infinity`.
pub fn number_text(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let magnitude = value.abs();
    if (1e-6..1e21).contains(&magnitude) {
        return format!("{value}");
    }
    let written = format!("{value:e}");
    match written.split_once('e') {
        Some((mantissa, exponent)) if !exponent.starts_with('-') => {
            format!("{mantissa}e+{exponent}")
        }
        _ => written,
    }
}

/// A number with `digits` decimals: an exact tie rounds away from zero, where Rust's formatting
/// rounds it to even; from 1e21 on, and not finite, as [`number_text`] writes it.
pub fn fixed(value: f64, digits: u32) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return number_text(value);
    }
    if value < 0.0 {
        return format!("-{}", fixed(-value, digits));
    }
    let value = value.abs();
    // A tie at `digits` decimals is an odd multiple of 2^-(digits + 1), and only that.
    let scaled = value * f64::from(2u32.saturating_pow(digits + 1));
    if digits <= 20 && scaled.fract() == 0.0 && scaled % 2.0 == 1.0 && scaled < 9_007_199_254_740_992.0 {
        let rounded = (scaled as u128 * 5u128.pow(digits)).div_ceil(2);
        let unit = 10u128.pow(digits);
        return if digits == 0 {
            rounded.to_string()
        } else {
            format!("{}.{:0width$}", rounded / unit, rounded % unit, width = digits as usize)
        };
    }
    format!("{value:.*}", digits as usize)
}

/// Text as a number: trimmed, empty is 0, decimal with an optional exponent, `Infinity`, or
/// unsigned 0x, 0o and 0b integers; NaN otherwise.
pub fn parse_number(text: &str) -> f64 {
    let text = trim_space(text);
    match text {
        "" => return 0.0,
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let bytes = text.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix > 0 {
            let mut number = 0.0;
            for character in text[2..].chars() {
                match character.to_digit(radix) {
                    Some(digit) => number = number * f64::from(radix) + f64::from(digit),
                    None => return f64::NAN,
                }
            }
            return number;
        }
    }
    if is_decimal_literal(bytes) { text.parse().unwrap_or(f64::NAN) } else { f64::NAN }
}

/// `[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?`, the decimals [`parse_number`] reads.
fn is_decimal_literal(bytes: &[u8]) -> bool {
    let digits =
        |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|byte| byte.is_ascii_digit()).count();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digits(at);
    at += whole;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        fraction = digits(at);
        at += fraction;
    }
    if whole == 0 && fraction == 0 {
        return false;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let exponent = digits(at);
        if exponent == 0 {
            return false;
        }
        at += exponent;
    }
    at == bytes.len()
}

/// Millimetres as NC words carry them: rounded to 6 decimals.
pub fn round_millimetres(value: f64) -> f64 {
    parse_number(&fixed(value, 6))
}

/// Plain decimal millimetres without exponent notation, for NC words and messages.
pub fn format_millimetres(value: f64) -> String {
    number_text(round_millimetres(value))
}

/// A number to 4 decimals without trailing zeros: [`fixed`] to 4 decimals, read back and
/// written as [`number_text`] writes it.
pub fn decimal_4(value: f64) -> String {
    number_text(parse_number(&fixed(value, 4)))
}

/// A whole number with its thousands separated by commas: 1,000,000.
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// A number with its thousands separated by commas and at most three decimals, without trailing
/// zeros: 1,234.5. A negative number keeps its sign where it rounds to zero, and so does -0; not
/// finite, `NaN`, `∞` and `-∞`.
pub fn grouped_decimal(value: f64) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN".to_owned()
        } else if value > 0.0 {
            "∞".to_owned()
        } else {
            "-∞".to_owned()
        };
    }
    let three = fixed(value.abs(), 3);
    let (whole, fraction) = three.split_once('.').unwrap_or((&three, ""));
    let fraction = fraction.trim_end_matches('0');
    let mut text = String::new();
    if value.is_sign_negative() {
        text.push('-');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if !fraction.is_empty() {
        text.push('.');
        text.push_str(fraction);
    }
    text
}

/// The nearest integer, a half rounding up (towards +∞).
pub fn round_half_up(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// The smaller of two numbers; NaN when either is.
pub fn nan_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

/// The larger of two numbers; NaN when either is.
pub fn nan_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// The sign of a number: 1 or -1, and 0, -0 and NaN as they are.
pub fn sign(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        value
    }
}

/// The length of a vector: its components scaled by the largest and their squares summed with
/// compensation, so the result is the same to the last bit wherever it is computed.
pub fn hypot(values: &[f64]) -> f64 {
    let max = values.iter().fold(0.0f64, |max, value| max.max(value.abs()));
    if max == 0.0 || !max.is_finite() {
        return max;
    }
    let (mut sum, mut compensation) = (0.0f64, 0.0f64);
    for value in values {
        let ratio = value.abs() / max;
        let summand = ratio * ratio - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}
