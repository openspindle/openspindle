//! Every change to the workspace, as the one writer takes it (`WorkspaceCommand`), and what
//! `setup.setup` changes.

use super::super::saved_positions::SavedPosition;
use crate::models::composition::{Model, ModelEdit};
use crate::models::model::ProjectModel;
use crate::operations::operation::{Operation, OperationSource};
use crate::operations::toolpath_parts::PartPoint;
use crate::setup::part::ProgramPart;
use crate::setup::setup::{Group, ProgramAssembly, Setup};
use crate::setup::uses::OccurrenceEdit;
use crate::tools::tool::Tool;
use openspindle_machine_contract::anchors::AnchorConfiguration;
use openspindle_machine_contract::assists::SetupAssists;
use openspindle_machine_contract::height_map::HeightMap;
use openspindle_machine_contract::snapshot::ToolSetterReading;
use openspindle_rules::RuleSettings;
use serde::{Deserialize, Deserializer, Serialize};

use super::*;

/// A field that may be absent (`None`), null (`Some(None)`) or a value.
pub(super) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

/// What `setup.setup` changes: its assists. Where its occurrences are changes through `setup.use`, its
/// machine through `setups.machine` and `setup.machine`, and its stock through `setup.stock`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assists: Option<SetupAssists>,
}

/// Every change to the workspace is one of these; `apply_command` is the only writer. Maps of
/// tool numbers to library tools (`preferredTools`, `tools`) are lists of `[number, toolId]`
/// pairs, in the order the Map holds them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum WorkspaceCommand {
    #[serde(rename = "setups.add")]
    SetupsAdd {
        setups: Vec<Setup>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        select: Option<bool>,
        /// The Models library's models their occurrences are of, which the project then keeps.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        models: Vec<Model>,
    },
    /// The empty setup stays as a setup of the user's own: setups added later go beside it.
    #[serde(rename = "setup.keep")]
    SetupKeep { setup_id: String },
    #[serde(rename = "setup.remove")]
    SetupRemove { setup_id: String },
    #[serde(rename = "setup.select")]
    SetupSelect { setup_id: Option<String> },
    #[serde(rename = "setup.move")]
    SetupMove { setup_id: String, target_id: String },
    /// An empty name removes the setup's own: it shows as "Setup N" again.
    #[serde(rename = "setup.rename")]
    SetupRename { setup_id: String, name: String },
    /// The setup without its stock.
    #[serde(rename = "setup.stock.remove")]
    SetupStockRemove { setup_id: String },
    /// A model of the project's (a stock's, its part's, a fixture's it keeps) changed by `edit`.
    #[serde(rename = "project.model")]
    ProjectModel { model: String, edit: ModelEdit },
    /// The setup's part, as its CAM program models it again: its model becomes the project's,
    /// placed on the setup's work origin where the program had it. Other setups whose part is of
    /// the same design (`same_design`) take the model where they have theirs. Null leaves the setup
    /// without one. `meshes` are those the part's model draws that the project lacks, which become
    /// the project's.
    #[serde(rename = "setup.part")]
    SetupPart {
        setup_id: String,
        part: Option<ProgramPart>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        meshes: Vec<ProjectModel>,
    },
    /// The setup's part set by hand from a model, its mesh in its own coordinates: it becomes
    /// the project's, its box's bottom-front-left corner on the stock's (on the table's origin
    /// without stock). Other setups keep theirs as `setup.part` has them keep it. `meshes` as
    /// `setup.part` has them.
    #[serde(rename = "setup.partModel")]
    SetupPartModel { setup_id: String, part: Model, meshes: Vec<ProjectModel> },
    #[serde(rename = "setup.assists")]
    SetupAssists { setup_id: String, patch: SetupPatch },
    /// An edit of one of the setup's occurrences (`with_use_edit`); `model` is the Models library's model
    /// an occurrence added is of, which the project then keeps.
    #[serde(rename = "setup.occurrence")]
    SetupOccurrence {
        setup_id: String,
        edit: Box<OccurrenceEdit>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<Box<Model>>,
    },
    /// The project's machine: its device (None for none), which every setup on that device, or on
    /// none, is set up for; each setup stays on its machine model.
    #[serde(rename = "setups.machine")]
    SetupsMachine { device_id: Option<String> },
    /// The setup set up on the machine model `model`, kept among the project's.
    #[serde(rename = "setup.machine")]
    SetupMachine { setup_id: String, model: Box<Model> },
    /// Models the project keeps in place of those of their ids (`used_models`): an edit of one in
    /// the Models library, which reaches every setup that uses it. Models the project does not keep
    /// are left out.
    #[serde(rename = "models.put")]
    ModelsPut { models: Vec<Model> },
    #[serde(rename = "setup.dismissNotice")]
    SetupDismissNotice { setup_id: String, notice_id: String },
    /// The setup set up as its program describes it (`with_program_setup`), as the program's
    /// importer worked it out against the setup: a program imported or updated sets it up again.
    #[serde(rename = "setup.programAssembly")]
    SetupProgramAssembly { setup_id: String, program: Box<ProgramAssembly> },
    /// A device's tool setter was read: setups on that device follow the reading
    /// (`followed_tool_setter`).
    #[serde(rename = "toolSetter.sync")]
    ToolSetterSync { device_id: String, reading: ToolSetterReading },
    /// A device's anchors were read: setups on that device put their table's origin at its
    /// Anchor 1 (`with_anchors_read`).
    #[serde(rename = "anchors.sync")]
    AnchorsSync { device_id: String, read: AnchorConfiguration },
    #[serde(rename = "operation.add")]
    OperationAdd {
        setup_id: String,
        operation: Operation,
        /// Library tools meant for the operation's own tool numbers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preferred_tools: Option<Vec<(Option<i64>, String)>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    #[serde(rename = "operation.remove")]
    OperationRemove { setup_id: String, operation_id: String },
    #[serde(rename = "operation.move")]
    OperationMove { setup_id: String, operation_id: String, index: usize },
    #[serde(rename = "operation.rename")]
    OperationRename { setup_id: String, operation_id: String, name: String },
    #[serde(rename = "operation.stopBefore")]
    OperationStopBefore { setup_id: String, operation_id: String, value: bool },
    /// Leaves the operation out of what its setup machines (`active_setup`), or back in.
    #[serde(rename = "operation.suppress")]
    OperationSuppress { setup_id: String, operation_id: String, value: bool },
    /// The parts of the operation's toolpath it leaves out, by their middles (`toolpath_parts`).
    #[serde(rename = "operation.suppressParts")]
    OperationSuppressParts { setup_id: String, operation_id: String, points: Vec<PartPoint> },
    #[serde(rename = "operation.source")]
    OperationSource {
        setup_id: String,
        operation_id: String,
        source: OperationSource,
        /// When set, the change is refused unless the operation is still at this revision.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_revision: Option<i64>,
    },
    /// Library tools for the operation's own tool numbers; shared entries keep their tools.
    #[serde(rename = "operation.tools")]
    OperationTools { setup_id: String, operation_id: String, tools: Vec<(Option<i64>, String)> },
    #[serde(rename = "tool.assign")]
    ToolAssign { setup_id: String, number: Option<i64>, tool_id: Option<String> },
    #[serde(rename = "tool.renumber")]
    ToolRenumber { setup_id: String, from: i64, to: i64 },
    #[serde(rename = "groups.set")]
    GroupsSet { setup_id: String, groups: Vec<Group> },
    /// The tools of `tools` the project does not have yet (by id): the program tools and catalog
    /// tools an import binds.
    #[serde(rename = "tools.add")]
    ToolsAdd { tools: Vec<Tool> },
    #[serde(rename = "library.tools")]
    LibraryTools {
        tools: Vec<Tool>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        default_tool_id: Option<Option<String>>,
    },
    /// Saved as a project file.
    #[serde(rename = "project.saved")]
    ProjectSaved { file_name: String },
    #[serde(rename = "heightMap.store")]
    HeightMapStore { map: HeightMap },
    /// The project's rule settings, kept without those equal to the rules' defaults; settings
    /// that report every rule as the current ones do leave the workspace as it was.
    #[serde(rename = "ruleSettings.set")]
    RuleSettingsSet { settings: RuleSettings },
    /// Keeps a machine position under a name, after the others (`add_saved_position`).
    #[serde(rename = "savedPosition.add")]
    SavedPositionAdd { position: SavedPosition },
    #[serde(rename = "savedPosition.rename")]
    SavedPositionRename { id: String, name: String },
    #[serde(rename = "savedPosition.remove")]
    SavedPositionRemove { id: String },
    #[serde(rename = "workspace.replace")]
    WorkspaceReplace { state: Box<WorkspaceState> },
    /// Applies every command in order, or none of them: the first refusal refuses the batch.
    #[serde(rename = "batch")]
    Batch { commands: Vec<WorkspaceCommand> },
}
