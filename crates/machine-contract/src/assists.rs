//! What a setup sets the machine's assists to while it runs.

use serde::{Deserialize, Serialize};

/// "device" keeps whatever the machine is set to; explicit modes persist after the job.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssistMode {
    #[default]
    Device,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssistKey {
    Vacuum,
    Blow,
    BedClean,
    AntiStatic,
}

impl AssistKey {
    pub const ALL: [Self; 4] = [Self::Vacuum, Self::Blow, Self::BedClean, Self::AntiStatic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vacuum => "Vacuum",
            Self::Blow => "Air blow",
            Self::BedClean => "Bed cleaning",
            Self::AntiStatic => "Anti-static",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupAssists {
    pub vacuum: AssistMode,
    pub blow: AssistMode,
    pub bed_clean: AssistMode,
    pub anti_static: AssistMode,
}

impl SetupAssists {
    /// Every assist as the machine is set to.
    pub const DEVICE: Self = Self {
        vacuum: AssistMode::Device,
        blow: AssistMode::Device,
        bed_clean: AssistMode::Device,
        anti_static: AssistMode::Device,
    };

    pub fn get(&self, key: AssistKey) -> AssistMode {
        match key {
            AssistKey::Vacuum => self.vacuum,
            AssistKey::Blow => self.blow,
            AssistKey::BedClean => self.bed_clean,
            AssistKey::AntiStatic => self.anti_static,
        }
    }
}
