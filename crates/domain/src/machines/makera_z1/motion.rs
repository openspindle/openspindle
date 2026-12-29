//! How the Z1 moves, as its firmware (1.1.2) plans it: the limits its configuration
//! sets, which Robot.cpp, Planner.cpp, Conveyor.cpp and PWMSpindleControl.cpp read, and the
//! blocks that stop it between moves (Robot.cpp, PWMSpindleControl.cpp, Player.cpp).
//!
//! Nothing of the domain but motion::limits, so the Z1 simulator can use it as it is.

use std::collections::HashMap;
use std::sync::LazyLock;

use openspindle_nc::block::is_space;

use crate::motion::limits::{MachineLimits, MotionModel, MotionStop, MotionWait, NcWordLike, SpindleDelay};

/// The motion settings the firmware builds in from `src/configZ1.default` and loads before the
/// machine's own configuration, which overrides them: MakeraInc/MakeraZ1Firmware v1.1.2 and
/// v1.1.3, whose two files last changed in 6b44dd0 (2026-08-11). configZ1Pro.default sets the same
/// for the Z1 Pro (it differs only in steps per mm, pins and the light), so both have these.
/// Rates in mm/min, acceleration in mm/s², junction deviation in mm, delays in seconds. Neither
/// sets a motor's own acceleration (`alpha_acceleration`…) or `z_acceleration`.
fn built_in(name: &str) -> Option<&'static str> {
    Some(match name {
        "default_feed_rate" => "1000",
        "default_seek_rate" => "2000",
        "alpha_max_rate" => "1200.0",
        "beta_max_rate" => "1200.0",
        "gamma_max_rate" => "600.0",
        "acceleration" => "150",
        "junction_deviation" => "0.01",
        "spindle.delay_on_s" => "8.0",
        "spindle.delay_off_s" => "4.0",
        _ => return None,
    })
}

/// The motors' and axes' configuration names, X Y Z.
const MOTORS: [&str; 3] = ["alpha", "beta", "gamma"];
const AXES: [&str; 3] = ["x", "y", "z"];
/// Robot.cpp's own axis speed limits, mm/min, which the Z1's configurations leave unset.
const AXIS_MAX_SPEEDS: [f64; 3] = [4000.0, 4000.0, 2000.0];

/// A configuration word: one or more characters, none whitespace or `#`.
fn is_word_character(character: char) -> bool {
    !is_space(character) && character != '#'
}

/// The leading word of `text` and what follows it; None when it has none.
fn leading_word(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|character| !is_word_character(character)).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// A line's key and value, as `/^[ \t]*([^\s#]+)[ \t]+([^\s#]+)/` reads them.
fn setting_of(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = leading_word(line.trim_start_matches([' ', '\t']))?;
    let after = rest.trim_start_matches([' ', '\t']);
    if after.len() == rest.len() {
        return None;
    }
    leading_word(after).map(|(value, _)| (key, value))
}

/// The settings a configuration file sets, as the firmware reads one (ConfigSource::process_line):
/// a line's first word is its key and its next its value, `#` starts a comment, and of the lines
/// that set a key the last wins.
fn settings_of(content: &str) -> HashMap<String, String> {
    // A UTF-8 document marker before the first key is not part of it.
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    // `\r\n` splits into a line and an empty one, which sets nothing.
    text.split(['\n', '\r'])
        .filter_map(setting_of)
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// The length of the digits at the start of `bytes`.
fn digits(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// ConfigValue::as_number: the number a value starts with, of the characters a number has.
fn number_of(value: Option<&str>) -> Option<f64> {
    let kept: String = value?
        .chars()
        .filter(|character| {
            character.is_ascii_digit()
                || matches!(character.to_ascii_lowercase(), 'a'..='f' | 'p' | 'x' | '.' | '-')
        })
        .collect();
    // /^-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?/i
    let bytes = kept.as_bytes();
    let mut end = usize::from(bytes.first() == Some(&b'-'));
    let whole = digits(&bytes[end..]);
    if whole > 0 {
        end += whole;
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            end += digits(&bytes[end..]);
        }
    } else if bytes.get(end) == Some(&b'.') && digits(&bytes[end + 1..]) > 0 {
        end += 1 + digits(&bytes[end + 1..]);
    } else {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(bytes.get(end + 1) == Some(&b'-'));
        let exponent = bytes.get(end + 1 + sign..).map_or(0, digits);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    kept[..end].parse::<f64>().ok()
}

/// A short digest of a configuration's text, to key the limits of one without a revision.
fn digest(content: &str) -> String {
    let hash = content
        .encode_utf16()
        .fold(0x811c_9dc5_u32, |hash, unit| (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193));
    format!("{hash:08x}")
}

/// The value where it is above 0; 0 otherwise, and for NaN.
fn non_negative(value: f64) -> f64 {
    if value > 0.0 { value } else { 0.0 }
}

/// The limits a configuration sets over the built-in ones, keyed `key`. An axis goes no faster
/// than its motor's `_max_rate`, its own `_axis_max_speed`, or the steps its motor can take
/// (`base_stepping_frequency` over `_steps_per_mm`, Robot::check_max_actuator_speeds).
fn limits_of(settings: &HashMap<String, String>, key: String) -> MachineLimits {
    let value =
        |name: &str| number_of(settings.get(name).map(String::as_str)).or_else(|| number_of(built_in(name)));
    // A setting the firmware uses only when it is more than 0.
    let positive = |name: &str| value(name).filter(|number| *number > 0.0);
    let stepping = positive("base_stepping_frequency").unwrap_or(100_000.0);
    let axis_rate: [f64; 3] = std::array::from_fn(|axis| {
        let motor = MOTORS[axis];
        let name = AXES[axis];
        let speed = format!("{name}_axis_max_speed");
        let steps = positive(&format!("{motor}_steps_per_mm"));
        let axis_speed = positive(&speed).unwrap_or(if value(&speed).is_none() {
            AXIS_MAX_SPEEDS[axis]
        } else {
            f64::INFINITY
        });
        let stepped = steps.map_or(f64::INFINITY, |steps| (stepping / steps).floor() * 60.0);
        positive(&format!("{motor}_max_rate")).unwrap_or(3000.0).min(axis_speed).min(stepped)
    });
    let axis_acceleration: [Option<f64>; 3] =
        std::array::from_fn(|axis| positive(&format!("{}_acceleration", MOTORS[axis])));
    MachineLimits {
        key,
        seek: positive("default_seek_rate").unwrap_or(3000.0),
        feed: positive("default_feed_rate").unwrap_or(1000.0),
        axis_rate,
        path_rate: positive("max_speed"),
        acceleration: positive("acceleration").unwrap_or(50.0),
        axis_acceleration: [
            axis_acceleration[0],
            axis_acceleration[1],
            axis_acceleration[2].or_else(|| positive("z_acceleration")),
        ],
        junction_deviation: value("junction_deviation").unwrap_or(0.05),
        z_junction_deviation: value("z_junction_deviation"),
        minimum_speed: non_negative(value("minimum_planner_speed").unwrap_or(0.0)),
        queue_size: value("planner_queue_size").unwrap_or(32.0).trunc().max(2.0) as usize,
        queue_delay: non_negative(value("queue_delay_time_ms").unwrap_or(100.0)) / 1000.0,
        line_segment: non_negative(value("mm_per_line_segment").unwrap_or(5.0)),
        arc_segment: non_negative(value("mm_per_arc_segment").unwrap_or(0.0)),
        arc_error: value("mm_max_arc_error").unwrap_or(0.002),
        // PWMSpindleControl keeps whole seconds; `delay_s` is the older name of the delay on.
        spindle_delay: SpindleDelay {
            on: non_negative(
                value("spindle.delay_on_s").or_else(|| value("spindle.delay_s")).unwrap_or(8.0).trunc(),
            ),
            off: non_negative(value("spindle.delay_off_s").unwrap_or(4.0).trunc()),
        },
    }
}

/// The Z1's limits where its configuration is not read: those its firmware builds in. Its seek
/// rate is `default_seek_rate`'s 2000 (Robot.cpp's own is 3000), the motors' rates bind before the
/// axes' 4000/4000/2000, the motors' own accelerations and `z_acceleration` are unset, lines go in
/// 5 mm blocks and arcs in chords by their error alone.
pub static Z1_DEFAULT_LIMITS: LazyLock<MachineLimits> =
    LazyLock::new(|| limits_of(&HashMap::new(), "makera-z1:defaults".to_owned()));

/// The limits a Z1's configuration file (`/sd/config.txt`) sets, at its `revision`.
pub fn read_z1_motion_limits(content: &str, revision: &str) -> MachineLimits {
    limits_of(&settings_of(content), format!("makera-z1:config:{revision}"))
}

/// M480 with a subcode: the firmware's 3D probing routines.
fn probes_origin(code: f64) -> bool {
    code.trunc() == 480.0 && code != 480.0
}

/// The value of a block's last word of a letter; None without one.
fn word_value(words: &[NcWordLike], letter: char) -> Option<f64> {
    words.iter().rev().find(|word| word.letter == letter).map(|word| word.value)
}

/// What a block makes the Z1 do between moves. G4 dwells P seconds (`grbl_mode` is on) and S
/// whole seconds more, and drains only when it dwells. M3 and M4, and M5 from on, empty the
/// queue; from off M3 and M4, and M5 from on, then dwell the spindle's delay. These, M400, the
/// program pauses (M0, M1, M600), the routines (M6, M495, M480.x, G28, G32) and the program's end
/// empty the queue first. G10, G53 and M220 do not stop it.
fn z1_stop(words: &[NcWordLike], spindle_on: bool, limits: &MachineLimits) -> Option<MotionStop> {
    let mut drain = false;
    let mut dwell = 0.0;
    let mut wait = None;
    let mut spindle = None;
    let mut on = spindle_on;
    for &NcWordLike { letter, value: code } in words {
        if letter == 'G' {
            if code == 4.0 {
                let seconds =
                    word_value(words, 'P').unwrap_or(0.0) + word_value(words, 'S').unwrap_or(0.0).trunc();
                if seconds > 0.0 {
                    drain = true;
                    dwell += seconds;
                }
            } else if code == 28.0 || code == 32.0 {
                drain = true;
            }
        } else if letter == 'M' {
            if code == 3.0 || code == 4.0 {
                drain = true;
                if !on {
                    dwell += limits.spindle_delay.on;
                }
                on = true;
                spindle = Some(true);
            } else if code == 5.0 {
                if on {
                    drain = true;
                    dwell += limits.spindle_delay.off;
                }
                on = false;
                spindle = Some(false);
            } else if code == 0.0 || code == 1.0 || code == 600.0 {
                drain = true;
                wait = Some(MotionWait::Pause);
            } else if code == 2.0 || code == 30.0 {
                drain = true;
                on = false;
                spindle = Some(false);
            } else if code == 6.0 || code == 400.0 || code == 495.0 || probes_origin(code) {
                drain = true;
            }
        }
    }
    if !drain && spindle.is_none() {
        return None;
    }
    Some(MotionStop { drain, dwell, wait, spindle })
}

/// The limits a configuration sets when it was read, else the built-in ones.
fn z1_limits(configuration: Option<&str>, revision: Option<&str>) -> MachineLimits {
    match configuration {
        None => Z1_DEFAULT_LIMITS.clone(),
        Some(configuration) => {
            let revision = revision.map_or_else(|| digest(configuration), str::to_owned);
            read_z1_motion_limits(configuration, &revision)
        }
    }
}

/// How the Z1 moves: by the limits its configuration sets when it was read, else by its built-in ones.
pub static Z1_MOTION: LazyLock<MotionModel> =
    LazyLock::new(|| MotionModel { defaults: Z1_DEFAULT_LIMITS.clone(), limits: z1_limits, stop: z1_stop });
