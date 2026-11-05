//! PCB's view models (P23): the PCB dialog, the PCB operation editor, its tool chooser and
//! Settings › PCB.

use openspindle_app::Command;
use openspindle_ports::{Edit, OperationId, ParamKey, ParamValue, PcbChange, SetupId};

use super::{ActionVm, EmptyVm, ToolCardVm};
use crate::vm::Availability;

/// The PCB dialog: Gerber and drill files dropped or chosen become operations on the setup.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbVm {
    /// "PCB".
    pub title: &'static str,
    /// "Back": to Add Operation, for a setup.
    pub back: Option<ActionVm>,
    /// "Choose Files" ("Importing files…" while they are read).
    pub choose: ActionVm,
    /// "Import from KiCad": a KiCad board, plotted to its Gerber and drill files.
    pub kicad: ActionVm,
    /// The drop area's line ("Drop Gerber and drill files or a KiCad board here").
    pub drop: &'static str,
    /// Why the files were not added.
    pub error: Option<String>,
    /// The setup dropped files go to.
    pub setup: Option<SetupId>,
    /// Dropped files are taken (the dialog is not reading any).
    pub accepts_drop: bool,
    pub close: ActionVm,
}

impl PcbVm {
    /// What dropping these files on the dialog emits.
    pub fn drop_files(&self, paths: Vec<std::path::PathBuf>) -> Command {
        Command::Pcb(openspindle_app::PcbCmd::Files { setup: self.setup.clone(), paths: Some(paths) })
    }
}

/// Where a PCB setting's number goes: the operation's setting, as the text the file keeps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PcbParamTarget {
    pub(crate) setup: SetupId,
    pub(crate) operation: OperationId,
    pub(crate) revision: i64,
    pub(crate) key: ParamKey,
}

impl PcbParamTarget {
    pub(crate) fn command(&self, value: f64) -> Command {
        Command::Edit(Edit::PcbSet {
            setup: self.setup.clone(),
            operation: self.operation.clone(),
            change: PcbChange::Value { key: self.key.clone(), value: ParamValue::Text(value.to_string()) },
            expected_revision: Some(self.revision),
        })
    }
}

/// The PCB operation's tool chooser: the library's tools, the recommended kinds first, then the
/// chosen tool's cutting presets.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbToolVm {
    /// "Select Tool".
    pub title: &'static str,
    pub setup: SetupId,
    pub operation: OperationId,
    pub revision: i64,
    pub tools: Vec<PcbToolRowVm>,
    /// "The tool library has no tools.", while it has none.
    pub empty: Option<EmptyVm>,
    /// The stock's material, which the suggested preset matches.
    pub material: Option<String>,
    /// The step after a tool with cutting presets.
    pub preset: PcbPresetStepVm,
    /// Whether the operation's tool can be set now.
    pub availability: Availability,
    pub cancel: ActionVm,
    pub close: ActionVm,
}

/// "Cutting Preset": the preset select, its first option "Select Preset", Keep current
/// values and Apply preset.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbPresetStepVm {
    pub title: &'static str,
    /// "Cutting Preset", explained by `hint`.
    pub label: &'static str,
    pub hint: &'static str,
    pub none: &'static str,
    pub keep: &'static str,
    pub apply: &'static str,
    /// Why Apply preset is off while no preset is chosen.
    pub choose_first: &'static str,
}

impl PcbToolVm {
    /// What choosing `tool` with `preset` (None keeps the current values) emits.
    pub fn choose(&self, tool: &str, preset: Option<String>) -> Command {
        Command::Edit(Edit::PcbSet {
            setup: self.setup.clone(),
            operation: self.operation.clone(),
            change: PcbChange::Tool { tool: tool.to_owned(), preset },
            expected_revision: Some(self.revision),
        })
    }

    /// The preset select's options for `tool`: no preset, then each of its presets by position.
    pub fn preset_options<'a>(&'a self, tool: &'a PcbToolRowVm) -> Vec<(Option<usize>, &'a str)> {
        let presets = tool.presets.iter().enumerate().map(|(index, (_, name))| (Some(index), name.as_str()));
        std::iter::once((None, self.preset.none)).chain(presets).collect()
    }

    /// The tool the preset step is about, as a card that only shows it.
    pub fn preset_card(&self, tool: &PcbToolRowVm) -> ToolCardVm {
        ToolCardVm { action: None, badge: None, selected: false, ..tool.card.clone() }
    }

    /// Keep current values: sets `tool` without a preset and closes the chooser.
    pub fn keep(&self, tool: &PcbToolRowVm) -> ActionVm {
        let command = self.choose(&tool.id, None);
        ActionVm::new(self.preset.keep, command, self.availability.clone()).then(self.close.command.clone())
    }

    /// Apply preset: sets `tool` with its `preset`th preset and closes the chooser; refused while
    /// none is chosen.
    pub fn apply(&self, tool: &PcbToolRowVm, preset: Option<usize>) -> ActionVm {
        let chosen = preset.and_then(|at| tool.presets.get(at)).map(|(id, _)| id.clone());
        let refusal = chosen.is_none().then_some(self.preset.choose_first);
        let command = self.choose(&tool.id, chosen);
        ActionVm::new(self.preset.apply, command, self.availability.clone())
            .then(self.close.command.clone())
            .refused_for(refusal)
    }
}

/// A tool the chooser offers.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbToolRowVm {
    pub id: String,
    /// Its card: "Recommended" when of a kind the operation usually takes, checked when it is the
    /// operation's tool. Its action sets it and closes the chooser when it has no presets; None
    /// when a click asks for a preset first.
    pub card: ToolCardVm,
    /// Its cutting presets (id, name).
    pub presets: Vec<(String, String)>,
    /// The preset suggested for the stock (named PCB, or for its material), by position.
    pub suggested: Option<usize>,
}

/// Settings › PCB.
#[derive(Clone, Debug, PartialEq)]
pub struct PcbSettingsVm {
    /// "pcb2gcode Executable".
    pub label: &'static str,
    /// The executable chosen; empty while pcb2gcode is found automatically.
    pub executable: String,
    /// The empty field's placeholder: "Automatic".
    pub placeholder: &'static str,
    /// Chooses the executable.
    pub choose: ActionVm,
    /// Clears the choice, when an executable is chosen.
    pub clear: Option<ActionVm>,
    /// "Version" of pcb2gcode, while it is ready.
    pub version: Option<super::ReadingVm>,
    /// What to do while it is not ready.
    pub notice: Option<String>,
    /// "Check Again", while it is not ready (pending while it checks).
    pub check: Option<ActionVm>,
    pub error: Option<String>,
}
