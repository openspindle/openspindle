//! The Z1's SD configuration file: the settings the app reads and
//! changes in its text, and one bounded download of it.

use openspindle_machine_contract::configuration::{CONFIGURATION_MAX_BYTES, PictureSize};
use openspindle_nc::numbers::number_text;

use super::codec::{FILE_BLOCK_BYTES, frame_types};
use super::transfer::{advertised_md5, is_completion, read_u16, read_u32};
use crate::firmware::adapter::{
    ConfigurationSetting, DownloadProtocol, InboundFrame, OutboundFrame, TransferError,
};

pub const MAKERA_CONFIGURATION_PATH: &str = "/sd/config.txt";

const VACUUM_DEFAULT_POWER_KEY: &str = "switch.vacuum.default_on_value";
const CAMERA_FRAME_SIZE_KEY: &str = "*mainboard.video_stream_framesize";

/// One active line of a key: where its value token starts, and the token.
struct Setting<'a> {
    value_start: usize,
    value: &'a str,
}

/// Ends a line, as JavaScript's multiline `^` and `$` take it.
fn is_line_terminator(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Match active lines of `key` and their first value token, allowing a preserved UTF-8 document marker.
///
/// The TS pattern `^﻿?[ \t]*KEY(?=[ \t\r\n]|$)[ \t]*([^ \t\r\n#]*)` (global, multiline),
/// scanned by hand as the regex crate has no lookahead; byte offsets stand for its UTF-16 ones.
fn settings<'a>(content: &'a str, key: &str) -> Vec<Setting<'a>> {
    let mut found = Vec::new();
    // Matches never overlap: a line start inside a match's value is not searched.
    let mut searched_to = 0;
    let line_starts = std::iter::once(0).chain(
        content
            .char_indices()
            .filter(|&(_, character)| is_line_terminator(character))
            .map(|(index, character)| index + character.len_utf8()),
    );
    for line_start in line_starts {
        if line_start < searched_to {
            continue;
        }
        let Some(line) = content.get(line_start..) else { continue };
        let line = line.strip_prefix('\u{FEFF}').unwrap_or(line);
        let line = line.trim_start_matches([' ', '\t']);
        let Some(rest) = line.strip_prefix(key) else { continue };
        if rest.chars().next().is_some_and(|next| !matches!(next, ' ' | '\t') && !is_line_terminator(next)) {
            continue;
        }
        let rest = rest.trim_start_matches([' ', '\t']);
        let value_start = content.len() - rest.len();
        let value_end = rest.find([' ', '\t', '\r', '\n', '#']).unwrap_or(rest.len());
        let value = rest.get(..value_end).unwrap_or_default();
        searched_to = value_start + value.len();
        found.push(Setting { value_start, value });
    }
    found
}

fn number_value(value: &str) -> Option<f64> {
    if !is_decimal(value) {
        return None;
    }
    value.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// `^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$`, ASCII digits only.
fn is_decimal(value: &str) -> bool {
    fn digits(text: &str) -> (&str, &str) {
        let end = text.find(|character: char| !character.is_ascii_digit()).unwrap_or(text.len());
        text.split_at(end)
    }
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    let (whole, rest) = digits(unsigned);
    let rest = match rest.strip_prefix('.') {
        Some(after) => {
            let (fraction, rest) = digits(after);
            if whole.is_empty() && fraction.is_empty() {
                return false;
            }
            rest
        }
        None if whole.is_empty() => return false,
        None => rest,
    };
    match rest.strip_prefix(['e', 'E']) {
        Some(exponent) => {
            let (power, rest) = digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent));
            !power.is_empty() && rest.is_empty()
        }
        None => rest.is_empty(),
    }
}

/// Change only the value token of the key's line, or add the line at the end when there is none;
/// preserve the rest of the file, including its line endings. A key on more than one line fails
/// with `duplicate`, as which of them the firmware keeps is not this writer's to decide.
fn with_setting(content: &str, key: &str, replacement: &str, duplicate: &str) -> Result<String, String> {
    let lines = settings(content, key);
    if lines.len() > 1 {
        return Err(duplicate.to_owned());
    }
    if let Some(setting) = lines.first() {
        let start = setting.value_start;
        let before = content.get(..start).unwrap_or_default();
        let after = content.get(start + setting.value.len()..).unwrap_or_default();
        let separator = if setting.value.is_empty() && !before.ends_with([' ', '\t']) { " " } else { "" };
        return Ok(format!("{before}{separator}{replacement}{after}"));
    }
    let newline = match content.find(['\r', '\n']) {
        Some(index) if content.get(index..).is_some_and(|rest| rest.starts_with("\r\n")) => "\r\n",
        Some(index) if content.get(index..).is_some_and(|rest| rest.starts_with('\r')) => "\r",
        _ => "\n",
    };
    let separator = if content.ends_with(['\r', '\n']) { "" } else { newline };
    Ok(format!("{content}{separator}{key} {replacement}{newline}"))
}

fn read_makera_vacuum_default_power(content: &str) -> Option<f64> {
    match settings(content, VACUUM_DEFAULT_POWER_KEY).as_slice() {
        [setting] => number_value(setting.value),
        _ => None,
    }
}

/// Fails when the file sets the vacuum's default power on more than one line.
fn with_makera_vacuum_default_power(content: &str, percent: f64) -> Result<String, String> {
    with_setting(
        content,
        VACUUM_DEFAULT_POWER_KEY,
        &number_text(percent),
        "The configuration contains duplicate vacuum default settings. Open Firmware configuration and remove the duplicate before saving vacuum power.",
    )
}

/// The ESP32 camera's frame sizes by number (`framesize_t`), as Espressif's camera driver lists
/// them: https://github.com/espressif/esp32-camera/blob/2bba0d1d57219ddacd18d2c5701927e1884a51d1/driver/sensor.c#L26-L54
const CAMERA_FRAME_SIZES: [(u32, u32); 25] = [
    (96, 96),
    (160, 120),
    (128, 128),
    (176, 144),
    (240, 176),
    (240, 240),
    (320, 240),
    (320, 320),
    (400, 296),
    (480, 320),
    (640, 480),
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 1024),
    (1600, 1200),
    (1920, 1080),
    (720, 1280),
    (864, 1536),
    (2048, 1536),
    (2560, 1440),
    (2560, 1600),
    (1088, 1920),
    (2560, 1920),
    (2592, 1944),
];

/// The camera's stream size the file sets, as the frame size's number (10 is 640 × 480).
fn read_makera_camera_picture(content: &str) -> Option<PictureSize> {
    let lines = settings(content, CAMERA_FRAME_SIZE_KEY);
    let [setting] = lines.as_slice() else { return None };
    let value = setting.value;
    if !(1..=2).contains(&value.len()) || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let index = value.parse::<usize>().ok()?;
    let &(width, height) = CAMERA_FRAME_SIZES.get(index)?;
    Some(PictureSize { width, height })
}

/// Sets the camera's stream size by its frame size's number; fails for a size the camera has
/// not, or when the file sets it on more than one line.
fn with_makera_camera_picture(content: &str, picture: PictureSize) -> Result<String, String> {
    let Some(frame_size) = CAMERA_FRAME_SIZES
        .iter()
        .position(|&(width, height)| width == picture.width && height == picture.height)
    else {
        return Err(format!("The camera has no {} × {} frame size.", picture.width, picture.height));
    };
    with_setting(
        content,
        CAMERA_FRAME_SIZE_KEY,
        &frame_size.to_string(),
        "The configuration contains duplicate camera video settings. Open Firmware configuration and remove the duplicate before saving the camera video.",
    )
}

/// The settings the file sets that the app reads on their own: the vacuum's default power and
/// the camera's stream size, where the file sets them once.
pub fn makera_settings(content: &str) -> Vec<ConfigurationSetting> {
    let mut settings = vec![];
    if let Some(percent) = read_makera_vacuum_default_power(content) {
        settings.push(ConfigurationSetting::VacuumDefaultPower(percent));
    }
    if let Some(picture) = read_makera_camera_picture(content) {
        settings.push(ConfigurationSetting::CameraPicture(picture));
    }
    settings
}

/// The file with one setting changed.
pub fn with_makera_setting(content: &str, setting: ConfigurationSetting) -> Result<String, String> {
    match setting {
        ConfigurationSetting::VacuumDefaultPower(percent) => {
            with_makera_vacuum_default_power(content, percent)
        }
        ConfigurationSetting::CameraPicture(picture) => with_makera_camera_picture(content, picture),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Start,
    Md5,
    View,
    Data,
    End,
    Done,
}

/// One read of the saved SD configuration, with no retries or arbitrary file paths.
pub struct MakeraConfigurationDownload {
    step: Stage,
    cancelled: bool,
    digest: Option<String>,
    blocks: u32,
    block_size: usize,
    sequence: u32,
    content: Vec<u8>,
}

impl Default for MakeraConfigurationDownload {
    fn default() -> Self {
        Self::new()
    }
}

impl MakeraConfigurationDownload {
    pub fn new() -> Self {
        Self {
            step: Stage::Start,
            cancelled: false,
            digest: None,
            blocks: 0,
            block_size: FILE_BLOCK_BYTES,
            sequence: 0,
            content: Vec::new(),
        }
    }

    fn request_block(&mut self) -> OutboundFrame {
        self.sequence = self.sequence.saturating_add(1);
        OutboundFrame::bytes(frame_types::FILE_DATA, self.sequence.to_be_bytes().to_vec())
    }

    /// The frames for an expected frame in the current stage; None for an unexpected one.
    fn advance(&mut self, frame: &InboundFrame) -> Result<Option<Vec<OutboundFrame>>, TransferError> {
        let data = frame.payload.as_slice();
        match self.step {
            Stage::Md5 => {
                if frame.kind == frame_types::FILE_MD5 {
                    self.digest = advertised_md5(data)?;
                    self.step = Stage::View;
                    return Ok(Some(vec![OutboundFrame::bytes(frame_types::FILE_VIEW, vec![])]));
                }
            }
            Stage::View => {
                if frame.kind == frame_types::FILE_VIEW && (data.len() == 4 || data.len() == 6) {
                    self.blocks = read_u32(data, 0);
                    self.block_size =
                        if data.len() == 6 { usize::from(read_u16(data, 4)) } else { FILE_BLOCK_BYTES };
                    if self.blocks < 1
                        || self.block_size < 1
                        || self.block_size > FILE_BLOCK_BYTES
                        || (u64::from(self.blocks) - 1) * self.block_size as u64
                            >= CONFIGURATION_MAX_BYTES as u64
                    {
                        return Err(TransferError("Invalid configuration file size.".into()));
                    }
                    self.content = Vec::with_capacity(
                        (self.blocks as usize).saturating_mul(self.block_size).min(CONFIGURATION_MAX_BYTES),
                    );
                    self.step = Stage::Data;
                    return Ok(Some(vec![self.request_block()]));
                }
            }
            Stage::Data => {
                if frame.kind == frame_types::FILE_DATA && data.len() > 4 && data.len() <= self.block_size + 4
                {
                    let chunk = data.get(4..).unwrap_or_default();
                    if read_u32(data, 0) != self.sequence {
                        return Err(TransferError("Unexpected configuration block sequence.".into()));
                    }
                    if self.content.len() + chunk.len() > CONFIGURATION_MAX_BYTES
                        || (self.sequence < self.blocks && chunk.len() != self.block_size)
                    {
                        return Err(TransferError("Invalid configuration block size.".into()));
                    }
                    self.content.extend_from_slice(chunk);
                    if self.sequence < self.blocks {
                        return Ok(Some(vec![self.request_block()]));
                    }
                    self.step = Stage::End;
                    return Ok(Some(vec![OutboundFrame::bytes(frame_types::FILE_END, vec![])]));
                }
            }
            Stage::End => {
                if is_completion(frame) {
                    self.step = Stage::Done;
                    return Ok(Some(vec![]));
                }
            }
            Stage::Start | Stage::Done => {}
        }
        Ok(None)
    }
}

impl DownloadProtocol for MakeraConfigurationDownload {
    fn finished(&self) -> bool {
        self.step == Stage::Done
    }

    /// Empty until the download has finished, where the TS getter throws "The configuration
    /// download is not complete."; the trait's `bytes` cannot fail.
    fn bytes(&self) -> &[u8] {
        if self.finished() { &self.content } else { &[] }
    }

    fn md5(&self) -> Option<&str> {
        self.digest.as_deref()
    }

    /// Nothing once started or cancelled, where the TS throws "The configuration download has
    /// already started."; the trait's `start` cannot fail, so that is logged instead.
    fn start(&mut self) -> Vec<OutboundFrame> {
        if self.step != Stage::Start || self.cancelled {
            log::warn!("The configuration download has already started.");
            return vec![];
        }
        self.step = Stage::Md5;
        vec![OutboundFrame::text(frame_types::FILE_START, format!("download {MAKERA_CONFIGURATION_PATH}\n"))]
    }

    fn cancel(&mut self) -> Vec<OutboundFrame> {
        if self.finished() || self.cancelled || self.step == Stage::Start {
            return vec![];
        }
        self.cancelled = true;
        vec![OutboundFrame::bytes(frame_types::FILE_CANCEL, vec![])]
    }

    fn receive(&mut self, frame: &InboundFrame) -> Result<Vec<OutboundFrame>, TransferError> {
        if self.cancelled {
            return Err(TransferError("The configuration download was cancelled.".into()));
        }
        if frame.kind == frame_types::FILE_CANCEL {
            return Err(TransferError("The machine cancelled the configuration download.".into()));
        }
        if frame.kind == frame_types::FILE_RETRY {
            return Err(TransferError("The machine requested a configuration download retry.".into()));
        }
        self.advance(frame)?
            .ok_or_else(|| TransferError("Unexpected configuration download response.".into()))
    }
}
