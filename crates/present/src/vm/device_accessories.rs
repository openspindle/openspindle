//! The Device Accessories card's view model (P08).

use openspindle_app::{Command, DeviceCmd, MachineCmd};
use openspindle_ports::{ConfigurationChange, WorkLightPrefs, WriteConfigurationRequest};

use super::{ActionVm, FieldGroupVm, HeaderVm, NumberFieldVm, NumberInput, Submit, SubmitVm};

/// The Device page's accessories: beep, the work light and the vacuum.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessoriesVm {
    /// "Accessories".
    pub header: HeaderVm,
    /// "Beep"; "Work Light" (its light and "Inactivity Timer", saved as it is committed);
    /// "Vacuum" (its switch and "Auto Vacuum": the vacuum turns on with the spindle).
    pub groups: Vec<FieldGroupVm>,
    /// The vacuum's default power, under its group.
    pub vacuum_power: VacuumPowerVm,
}

/// Where the inactivity timer goes: the preferences with it set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkLightTarget {
    pub(crate) prefs: WorkLightPrefs,
}

impl WorkLightTarget {
    /// Sets the inactivity timer to `value` (whole, within its range: the field's).
    pub(crate) fn commands(&self, value: f64) -> Vec<Command> {
        let mut prefs = self.prefs;
        prefs.inactivity_minutes = value.max(0.0) as u32;
        vec![Command::Device(DeviceCmd::WorkLight(prefs))]
    }
}

/// "Vacuum Power": the default the configuration saves, the field typed into (its placeholder
/// the saved value) and Save.
#[derive(Clone, Debug, PartialEq)]
pub struct VacuumPowerVm {
    /// "%", whole, 50–100; refused while the configuration is read.
    pub field: NumberFieldVm,
    /// The saved default, percent; None until the configuration is read.
    pub saved: Option<f64>,
    /// "Save" ("Saving…" while it saves): the value typed, once it is another than the saved one.
    pub save: SubmitVm<VacuumSave>,
    /// "Reload", after a read or save failed.
    pub reload: Option<ActionVm>,
}

impl VacuumPowerVm {
    /// The connection its configuration was read on: a draft belongs to it.
    pub fn connection(&self) -> Option<&str> {
        self.save.target().base.as_ref().map(|(_, connection)| connection.as_str())
    }
}

/// Save: the vacuum power typed, to the configuration it was read from.
#[derive(Clone, Debug, PartialEq)]
pub struct VacuumSave {
    saved: Option<f64>,
    /// The version and connection the configuration was read from.
    base: Option<(String, String)>,
}

impl VacuumSave {
    pub(crate) fn new(saved: Option<f64>, base: Option<(String, String)>) -> Self {
        Self { saved, base }
    }
}

impl Submit for VacuumSave {
    type Input = NumberInput;

    fn refusal(&self, typed: &NumberInput) -> Option<String> {
        match typed {
            Ok(Some(value)) if Some(*value) != self.saved => None,
            _ => Some(TYPE_A_POWER.to_owned()),
        }
    }

    fn command(&self, typed: &NumberInput) -> Option<Command> {
        let percent = typed.clone().ok().flatten()?;
        let (revision, connection_id) = self.base.clone()?;
        let change = ConfigurationChange::VacuumDefaultPower { vacuum_default_power: percent };
        Some(Command::Machine(MachineCmd::WriteConfiguration(WriteConfigurationRequest {
            change,
            revision,
            connection_id,
        })))
    }
}

/// Why Save waits while nothing new is typed.
pub(crate) const TYPE_A_POWER: &str = "Type a new vacuum power to save it.";
