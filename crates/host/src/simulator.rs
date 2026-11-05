use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fs::write_atomic;
use crate::listeners::Listeners;

/// Next to the Z1's own 2222, where `npm run sim:z1` listens unless told otherwise.
pub const SIMULATOR_PORT: u16 = 2223;
pub const SIMULATOR_HOST: &str = "127.0.0.1";
/// The speeds the simulator moves at: how many times faster than a Z1.
pub const SIMULATOR_SPEEDS: [u8; 5] = [1, 2, 5, 10, 20];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SimulatorSettings {
    pub enabled: bool,
    pub speed: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulatorPatch {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default, deserialize_with = "speed")]
    pub speed: Option<u8>,
}

fn speed<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u8>, D::Error> {
    let value = Option::<u8>::deserialize(deserializer)?;
    match value {
        Some(speed) if !SIMULATOR_SPEEDS.contains(&speed) => {
            Err(serde::de::Error::custom(format!("speed must be one of {SIMULATOR_SPEEDS:?}")))
        }
        other => Ok(other),
    }
}

/// The app's simulator: its settings, where it listens and whether it does.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimulatorStatus {
    pub settings: SimulatorSettings,
    pub host: &'static str,
    pub port: u16,
    pub running: bool,
    pub error: Option<String>,
}

/// Whether the simulator runs as its settings say, and why not when it does not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimulatorRun {
    pub running: bool,
    pub error: Option<String>,
}

/// The built-in Z1 simulator's settings, kept in simulator.json, and whether it runs. The desktop shell runs it: it follows the settings through
/// `on_change`, and says how that went through `set_run`.
pub struct SimulatorService {
    file: PathBuf,
    chosen: Mutex<(Option<bool>, Option<u8>)>,
    run: Mutex<SimulatorRun>,
    changes: Listeners<SimulatorSettings>,
    port: u16,
}

impl SimulatorService {
    pub fn new(user_data: &Path) -> Self {
        let file = user_data.join("simulator.json");
        let stored =
            fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let enabled = stored.as_ref().and_then(|value| value.get("enabled")?.as_bool());
        let speed = stored
            .as_ref()
            .and_then(|value| value.get("speed")?.as_u64())
            .and_then(|speed| u8::try_from(speed).ok())
            .filter(|speed| SIMULATOR_SPEEDS.contains(speed));
        let port = std::env::var("OPENSPINDLE_SIMULATOR_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .filter(|port| *port > 0)
            .unwrap_or(SIMULATOR_PORT);
        Self {
            file,
            chosen: Mutex::new((enabled, speed)),
            run: Mutex::default(),
            changes: Listeners::default(),
            port,
        }
    }

    pub fn settings(&self) -> SimulatorSettings {
        let (enabled, speed) = *self.chosen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        SimulatorSettings { enabled: enabled.unwrap_or(true), speed: speed.unwrap_or(1) }
    }

    pub fn status(&self) -> SimulatorStatus {
        let settings = self.settings();
        let run = self.run.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        SimulatorStatus {
            settings,
            host: SIMULATOR_HOST,
            port: self.port,
            running: run.running,
            error: run.error,
        }
    }

    /// Where it listens: SIMULATOR_PORT, or OPENSPINDLE_SIMULATOR_PORT's, so that it can run
    /// beside another app's simulator.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Called with the settings each time they change: the shell starts, stops or speeds it.
    pub fn on_change(&self, listener: impl Fn(&SimulatorSettings) + Send + Sync + 'static) -> u64 {
        self.changes.add(listener)
    }

    pub fn set_run(&self, run: SimulatorRun) {
        *self.run.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = run;
    }

    pub fn update(&self, patch: SimulatorPatch) -> io::Result<SimulatorStatus> {
        let mut chosen = self.chosen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let next = (patch.enabled.or(chosen.0), patch.speed.or(chosen.1));
        let mut stored = serde_json::json!({ "version": 1 });
        if let Some(enabled) = next.0 {
            stored["enabled"] = enabled.into();
        }
        if let Some(speed) = next.1 {
            stored["speed"] = speed.into();
        }
        let contents = format!("{}\n", serde_json::to_string_pretty(&stored).map_err(io::Error::other)?);
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(&self.file, contents.as_bytes())?;
        *chosen = next;
        drop(chosen);
        // The shell applies them at once: the status says how that went.
        self.changes.emit(&self.settings());
        Ok(self.status())
    }
}
