//! What importing reads programs with, and the setups it starts for them.

use std::sync::Arc;

use super::setups::{is_empty_placeholder, kept_setup};
use crate::machines::catalog::{definition_for_setup, definition_of_assembly};
use crate::machines::definition::MachineDefinition;
use crate::models::composition::{Assembly, Model, ModelSource};
use crate::models::library::definition_models;
use crate::nc::cam_markers::ProgramTools;
use crate::setup::composition::SetupModels;
use crate::setup::machine::machine_model;
use crate::setup::setup::{AssemblyStart, Setup, create_setup, new_assembly};
use crate::tools::tool::Tool;
use crate::workspace::workspace::WorkspaceState;

/// Where setups created from plain programs are set up: the machine's machine definition and model, and its
/// device.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupPlacement {
    pub definition: &'static MachineDefinition,
    /// The machine model (the user's own copy of the machine definition's a device's reads edit); None for the
    /// machine definition's.
    pub machine: Option<Model>,
    pub device_id: Option<String>,
}

/// What importing reads programs with. The libraries are shared, as the workspace shares them,
/// so a context changed for one call (`ImportContext { numbered_tools: false, ..context.clone() }`)
/// copies little.
#[derive(Debug, Clone)]
pub struct ImportContext {
    pub tools: Arc<Vec<Tool>>,
    /// Whether a tool number the program does not describe takes the library tool with that
    /// post-processor number; tools it describes take the one the description fits either way.
    /// Autodesk Fusion's numbers do not identify cutters in the library. True unless said
    /// otherwise.
    pub numbered_tools: bool,
    /// What the whole program says of its tools, for a part split off it: the header of a post
    /// describes the tools its later parts use.
    pub described_tools: Option<Arc<ProgramTools>>,
    pub placement: SetupPlacement,
    /// The Models library's models, which a program's fixtures are found among by name besides
    /// the machine definitions'.
    pub models: Arc<Vec<Model>>,
    /// The setup plain programs keep of the empty setup they replace (see `kept_setup`).
    pub assembly: Option<Assembly>,
    /// When the import happens (ms since the epoch, as `Date.now()`), which dates its notices.
    pub now: f64,
    /// The markers the program being read came with outside its NC (such as the sidecar
    /// OpenSpindle's Autodesk Fusion post writes), read as if they ended it and kept with its
    /// operations; None for most. Each program's own: a plan sets it per program
    /// (`PlannedProgram::markers`).
    pub markers: Option<Arc<str>>,
}

impl ImportContext {
    /// A context of the library tools and placement alone: tools numbered, nothing else set.
    pub fn new(tools: Arc<Vec<Tool>>, placement: SetupPlacement, now: f64) -> Self {
        Self {
            tools,
            numbered_tools: true,
            described_tools: None,
            placement,
            models: Arc::new(Vec::new()),
            assembly: None,
            now,
            markers: None,
        }
    }
}

/// The models an import's setups are of: the Models library's, its machine model and the machine definitions'.
struct ContextModels<'a>(&'a ImportContext);

impl ModelSource for ContextModels<'_> {
    fn model(&self, id: &str) -> Option<&Model> {
        let context = self.0;
        context
            .models
            .iter()
            .chain(&context.placement.machine)
            .chain(definition_models())
            .find(|model| model.id == id)
    }
}

impl ImportContext {
    /// The machine definition of `setup`'s machine, its model among the context's (`definition_of_assembly`).
    pub fn definition_of(&self, setup: &Assembly) -> Option<&'static MachineDefinition> {
        definition_of_assembly(setup, &ContextModels(self))
    }
}

/// What a new setup starts with: the stock model `stock`, on `placement`.
pub fn setup_start<'a>(stock: Option<&'a Model>, placement: &'a SetupPlacement) -> AssemblyStart<'a> {
    AssemblyStart {
        definition: placement.definition,
        machine: placement.machine.as_ref(),
        stock,
        device_id: placement.device_id.clone(),
    }
}

/// An empty setup for generated operations, without stock, on the selected profile.
pub fn new_setup(context: &ImportContext) -> Setup {
    let plate = create_setup(new_assembly(setup_start(None, &context.placement)), Vec::new());
    with_library_models(plate, context, &[])
}

/// A setup with the models its occurrences are of (`Setup::models`), of the context's library and
/// `stocks` (stock models it may place), which the project keeps once it takes it.
pub fn with_library_models(plate: Setup, context: &ImportContext, stocks: &[Model]) -> Setup {
    let machine = context.placement.machine.iter();
    let pool: Vec<Model> = context.models.iter().chain(stocks).chain(machine).cloned().collect();
    let models = SetupModels::of(&plate.assembly, &pool);
    Setup { models, ..plate }
}

/// A file's name without its extension: "1002_top_1_Face3_T1".
pub fn stem(file_name: &str) -> &str {
    match file_name.rsplit_once('.') {
        Some((stem, extension))
            if !extension.is_empty() && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => file_name,
    }
}

/// The workspace's selected setup.
fn selected_setup(state: &WorkspaceState) -> Option<&Setup> {
    let id = state.selected_setup_id.as_deref()?;
    state.setups.iter().map(|plate| &**plate).find(|plate| plate.id == id)
}

/// The machine imported programs are read for: the selected setup's, else the one new setups are
/// set up on (`ImportContext::placement`); None for a selected setup on a machine no machine definition has.
pub fn import_definition(
    state: &WorkspaceState,
    context: &ImportContext,
) -> Option<&'static MachineDefinition> {
    selected_setup(state).map_or(Some(context.placement.definition), definition_for_setup)
}

/// The machine of an empty setup, for the setup that replaces it: its machine definition, its machine model and
/// its device; None on a machine no machine definition has.
pub(super) fn machine_of(plate: &Setup) -> Option<SetupPlacement> {
    let kit = definition_for_setup(plate)?;
    Some(SetupPlacement {
        definition: kit,
        machine: machine_model(&plate.assembly, &plate.source()).cloned(),
        device_id: plate.assembly.device_id.clone(),
    })
}

/// What new setups start from: the tool library, the Models
/// library's models (`models`), and the assembly of the empty setup they replace (the setup a new
/// project starts with) or else the project's machine's profile (`project_placement`, the app's
/// `projectPlacement`). Once stock is set up on the empty setup, they keep its whole assembly
/// (`kept_setup`). `now` dates the notices importing gives. None where there is no machine to set
/// setups up on: the project's (`project_placement`) or the empty setup's has no machine definition.
pub fn import_context(
    state: &WorkspaceState,
    project_placement: Option<SetupPlacement>,
    models: Arc<Vec<Model>>,
    now: f64,
) -> Option<ImportContext> {
    let empty = selected_setup(state).filter(|plate| is_empty_placeholder(plate));
    let placement = match empty {
        Some(empty) => machine_of(empty)?,
        None => project_placement?,
    };
    Some(ImportContext {
        models,
        assembly: empty.and_then(kept_setup).cloned(),
        ..ImportContext::new(state.tools.clone(), placement, now)
    })
}
