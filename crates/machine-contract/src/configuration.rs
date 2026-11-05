//! The machine's saved configuration.

use serde::{Deserialize, Serialize};

use crate::primitives::is_uuid;
use crate::{Invalid, check};

pub const CONFIGURATION_MAX_BYTES: usize = 256 * 1024;

/// The vacuum's default power a write accepts, in percent.
pub const VACUUM_DEFAULT_POWER_RANGE: std::ops::RangeInclusive<u32> = 50..=100;

/// The saved text, including comments and whitespace; no firmware commands are executed.
pub fn validate_configuration_content(content: &str) -> Result<(), Invalid> {
    check(!content.is_empty(), "The configuration cannot be empty.")?;
    check(content.encode_utf16().count() <= CONFIGURATION_MAX_BYTES, "The configuration is too large.")?;
    check(content.len() <= CONFIGURATION_MAX_BYTES, "The configuration must be at most 256 KiB.")?;
    check(
        content.chars().all(|character| {
            let code = character as u32;
            code != 127 && (code >= 32 || code == 9 || code == 10 || code == 13)
        }),
        "Remove control characters from the configuration.",
    )?;
    check(
        content.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).any(|line| {
            let setting = line.split('#').next().unwrap_or("").trim();
            let mut words = setting.split_whitespace();
            words.next().is_some() && words.next().is_some()
        }),
        "The configuration needs at least one setting.",
    )
}

/// A picture's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareConfiguration {
    pub path: String,
    pub content: String,
    /// The saved vacuum default, including values outside the editable range; None when unknown.
    pub vacuum_default_power: Option<f64>,
    /// The size of the camera's stream the configuration sets; None when it sets none.
    pub camera_picture: Option<PictureSize>,
    pub revision: String,
    pub connection_id: String,
    pub fetched_at: f64,
}

/// A revision: the configuration's MD5, lowercase hex.
pub fn is_revision(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What to change, saved only to the connection and version from which the editor read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigurationChange {
    Content {
        content: String,
    },
    #[serde(rename_all = "camelCase")]
    VacuumDefaultPower {
        vacuum_default_power: f64,
    },
    #[serde(rename_all = "camelCase")]
    CameraPicture {
        camera_picture: PictureSize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteConfigurationRequest {
    #[serde(flatten)]
    pub change: ConfigurationChange,
    pub revision: String,
    pub connection_id: String,
}

impl WriteConfigurationRequest {
    pub fn validate(&self) -> Result<(), Invalid> {
        check(is_revision(&self.revision), "Expected the configuration's revision.")?;
        check(is_uuid(&self.connection_id), "Expected a connection id.")?;
        match &self.change {
            ConfigurationChange::Content { content } => validate_configuration_content(content),
            ConfigurationChange::VacuumDefaultPower { vacuum_default_power: power } => check(
                power.fract() == 0.0
                    && (f64::from(*VACUUM_DEFAULT_POWER_RANGE.start())
                        ..=f64::from(*VACUUM_DEFAULT_POWER_RANGE.end()))
                        .contains(power),
                "Vacuum power is 50–100%.",
            ),
            ConfigurationChange::CameraPicture { camera_picture } => {
                check(camera_picture.width > 0 && camera_picture.height > 0, "Choose a picture size.")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteConfigurationResult {
    pub configuration: FirmwareConfiguration,
    pub after_restart: bool,
}
