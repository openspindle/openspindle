//! PCB operations: importing Gerber and drill files as pending operations,
//! their editor's changes, saving what pcb2gcode made, and the read side the editor shows. The
//! tool slots a program selects and the tool assignments it runs with are the domain's
//! (`pcb::generation`, `pcb::operation_assignments`).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use openspindle_domain::file_link::FileLink as DomainLink;
use openspindle_domain::operations::operation::{
    Operation, OperationOverrides, OperationSource, PcbSource as DomainSource, create_operation,
};
use openspindle_domain::pcb::generation::{generated_tool_slots, multiple_tools_message};
use openspindle_domain::pcb::inputs::{has_accepted_extension, match_inputs};
use openspindle_domain::pcb::manifest::{
    DrillMethod, GroupId, LIMITS, PARAMETERS, ParameterDefinition, ParameterKind, is_drill_file,
};
use openspindle_domain::pcb::operation_assignments::{sync_operation_assignments, tool_assignments};
use openspindle_domain::pcb::operation_data::{
    OPERATION_DATA_BYTES, PCBOperationData, Values, data_bytes, new_data, operation_name, read_data,
    stable_json,
};
use openspindle_domain::pcb::operation_settings::{
    GEOMETRY_FIELDS, MILL_DRILL, OperationGroup, drill_method, operation_group, operation_kind,
    operation_kind_label, operation_kinds, operation_role, recommended_kinds, tool_fields, tool_values,
};
use openspindle_domain::setup::setup::{Setup, create_setup};
use openspindle_domain::tools::tool::Tool;
use openspindle_domain::workspace::workspace::{WorkspaceCommand, WorkspaceState};
use openspindle_nc::numbers::{fixed, number_text, parse_number};
use openspindle_ports::host::{PcbFile, PcbRequest};
use openspindle_ports::{
    ChoiceKey, Edit, FileLink, LockReason, OperationId, OperationOutline, OperationParam, ParamChoice,
    ParamIssue, ParamIssueKind, ParamKey, ParamValue, PcbChange, PcbOutline, PcbReason, PcbSource,
    ProjectReason, Reason, Refusal, SetupId,
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// At most this many files are imported at once.
const MAX_FILES: usize = 50;

pub(super) fn command(edit: &Edit, state: &WorkspaceState) -> Option<Result<WorkspaceCommand, Refusal>> {
    Some(match edit {
        Edit::PcbAdd { setup: plate, files } => add(state, plate.as_ref(), files),
        Edit::PcbSet { setup: plate, operation, change, expected_revision } => {
            set(state, plate, operation, change, *expected_revision)
        }
        Edit::PcbGenerated { setup: plate, operation, expected_revision, result } => {
            generated(state, plate, operation, *expected_revision, result.as_ref().map(|nc| &**nc))
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------
// Importing

fn domain_link(link: &FileLink) -> DomainLink {
    DomainLink { path: link.path.to_string_lossy().into_owned(), modified_at: link.modified_at }
}

/// One pending operation for each recognised file, on the setup, or on a new setup
/// in place of the empty starter setup (or when there is none).
fn add(
    state: &WorkspaceState,
    plate: Option<&SetupId>,
    files: &[PcbSource],
) -> Result<WorkspaceCommand, Refusal> {
    let mut operations = Vec::new();
    for file in files {
        // Only Gerber and drill files; anything else dropped with them is ignored.
        if !has_accepted_extension(&file.name) {
            continue;
        }
        if file.bytes.len() > LIMITS.input_file {
            return Err(Refusal::new(PcbReason::TooLargeSource { name: file.name.clone() }));
        }
        let content = String::from_utf8_lossy(&file.bytes);
        let matches = match_inputs(&file.name, &content);
        // Known non-machining Gerber layers should not create empty operations.
        if matches.is_empty() && content.to_ascii_lowercase().contains("tf.filefunction,") {
            continue;
        }
        // Any text file can end in .txt: only Excellon's M48 header makes it a drill file.
        if matches.is_empty() && file.name.to_ascii_lowercase().ends_with(".txt") {
            continue;
        }
        // Ambiguous and undetected files keep an empty role for the editor to set.
        let role = match matches.as_slice() {
            [only] => only.as_str(),
            _ => "",
        };
        let data = new_data(&file.name, &content, file.link.as_ref().map(domain_link), role);
        if data_bytes(&data) > OPERATION_DATA_BYTES {
            return Err(Refusal::new(PcbReason::TooLargeToKeep { name: file.name.clone() }));
        }
        let name = operation_name(&data);
        operations.push(create_operation(
            &name,
            OperationSource::Pcb(DomainSource { data, nc: None }),
            OperationOverrides::default(),
        ));
    }
    if operations.is_empty() {
        return Err(Refusal::new(PcbReason::NoSupportedFiles));
    }
    if operations.len() > MAX_FILES {
        return Err(Refusal::new(PcbReason::TooManyFiles { most: MAX_FILES }));
    }
    let chosen = plate.and_then(|id| state.setups.iter().find(|candidate| candidate.id == id.0));
    if let Some(target) = chosen.filter(|target| !target.example) {
        return Ok(WorkspaceCommand::Batch {
            commands: operations
                .into_iter()
                .map(|operation| WorkspaceCommand::OperationAdd {
                    setup_id: target.id.clone(),
                    operation,
                    preferred_tools: None,
                    index: None,
                })
                .collect(),
        });
    }
    // In place of the empty starter setup, keeping the stock set up there, else a new setup
    // without stock (`targetSetup`).
    let base = chosen.or_else(|| state.setups.iter().find(|candidate| candidate.example));
    let plate = match base.filter(|base| base.stock().is_some()) {
        Some(base) => create_setup(base.assembly.clone(), operations),
        None => {
            let plate = crate::new_setup::new_setup(state)
                .ok_or_else(|| Refusal::new(ProjectReason::AddSetupFirst))?;
            Setup { operations, ..plate }
        }
    };
    Ok(WorkspaceCommand::SetupsAdd { setups: vec![plate], select: Some(true), models: Vec::new() })
}

// ---------------------------------------------------------------------------------------------
// The operation and its data

/// The setup and PCB operation an edit names, with its data, or why it no longer can.
fn find<'a>(
    state: &'a WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
) -> Result<(&'a Setup, &'a Operation, &'a DomainSource), Refusal> {
    let gone = || Refusal::new(PcbReason::OperationGone);
    let plate = state.setups.iter().find(|candidate| candidate.id == plate.0).ok_or_else(gone)?;
    let operation = plate.operations.iter().find(|candidate| candidate.id == operation.0).ok_or_else(gone)?;
    match &operation.source {
        OperationSource::Pcb(source) => Ok((plate, operation, source)),
        _ => Err(gone()),
    }
}

fn current(operation: &Operation, expected: Option<i64>) -> Result<(), Refusal> {
    match expected {
        Some(revision) if revision != operation.revision => Err(Refusal::new(PcbReason::ChangedSinceRead)),
        _ => Ok(()),
    }
}

/// The operation's data as its editor works on it: with the workspace's tool assignments.
fn working_data(plate: &Setup, operation: &Operation, source: &DomainSource) -> PCBOperationData {
    match &source.nc {
        Some(nc) => sync_operation_assignments(&source.data, nc, &tool_assignments(plate, operation))
            .unwrap_or_else(|| source.data.clone()),
        None => source.data.clone(),
    }
}

fn role_of(data: &PCBOperationData) -> Option<&str> {
    Some(operation_role(&data.file)).filter(|role| !role.is_empty())
}

fn group_id(group: OperationGroup) -> GroupId {
    match group {
        OperationGroup::Isolation => GroupId::Isolation,
        OperationGroup::Mask => GroupId::Mask,
        OperationGroup::Drilling => GroupId::Drilling,
        OperationGroup::Outline => GroupId::Outline,
    }
}

fn library_tool<'a>(state: &'a WorkspaceState, id: &str) -> Option<&'a Tool> {
    (!id.is_empty()).then(|| state.tools.iter().find(|tool| tool.id == id)).flatten()
}

/// Defaults, then stock-derived depths and the drill method, then the tool and preset, then
/// explicit edits (`effectiveValues`).
fn effective_values(
    data: &PCBOperationData,
    method: DrillMethod,
    tool: Option<&Tool>,
    plate: &Setup,
) -> Values {
    let role = role_of(data);
    let mut values = Values::new();
    for parameter in PARAMETERS.iter() {
        let value = match parameter.kind {
            ParameterKind::Boolean { default } => Value::Bool(default),
            ParameterKind::Number { default, .. } => Value::String(number_text(default)),
            ParameterKind::Select { default, .. } => Value::String(default.to_owned()),
        };
        values.insert(parameter.id.to_owned(), value);
    }
    if let Some(stock) = plate.stock_box() {
        let height = stock.size()[2];
        let depth = |value: f64| Value::String(number_text(-parse_number(&fixed(value, 2))));
        values.insert("zcut".into(), depth(height + 0.2));
        values.insert("zdrill".into(), depth(height + 0.2));
        values.insert("zbridges".into(), depth((height - 0.6).max(0.0)));
    }
    let method_name = match method {
        DrillMethod::Drill => "drill",
        DrillMethod::Mill => "mill",
    };
    values.insert("drillMethod".into(), Value::String(method_name.into()));
    // Cutting values come from the library or an explicit edit, never example defaults.
    for key in tool_fields(role, method) {
        values.insert(key, Value::String(String::new()));
    }
    if let Some(tool) = tool {
        let preset = tool.presets.iter().find(|preset| preset.id == data.preset_id);
        values.extend(tool_values(role, method, Some(tool), preset, &data.values));
    }
    values.extend(data.values.clone());
    values
}

/// Whether the parameter is one this operation generates with.
fn relevant(parameter: &ParameterDefinition, group: GroupId, method: DrillMethod) -> bool {
    (parameter.group == group || parameter.group == GroupId::Board)
        && parameter.method.unwrap_or(method) == method
}

/// Only settings this operation generates with belong to its saved recipe (`recipeKey`).
fn recipe_key(data: &PCBOperationData, values: &Values) -> String {
    let group = operation_group(role_of(data)).map(group_id);
    let mut with_values = data.clone();
    with_values.values = values.clone();
    let method = drill_method(&with_values);
    let mut kept = Values::new();
    if let Some(group) = group {
        for parameter in PARAMETERS.iter().filter(|parameter| relevant(parameter, group, method)) {
            if let Some(value) = values.get(parameter.id) {
                kept.insert(parameter.id.to_owned(), value.clone());
            }
        }
    }
    let file = serde_json::to_value(&data.file).unwrap_or(Value::Null);
    stable_json(&serde_json::json!({
        "file": file,
        "values": kept,
        "toolId": data.tool_id,
        "presetId": data.preset_id,
    }))
}

/// The recipe of the saved program; None while the operation is pending.
fn generated_recipe(source: &DomainSource) -> Option<String> {
    source.nc.as_ref()?;
    let json = serde_json::to_value(&source.data).ok()?;
    let data = read_data(&json)?;
    let values = data.generated_values.clone().unwrap_or_else(|| data.values.clone());
    Some(recipe_key(&data, &values))
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number_text(number.as_f64().unwrap_or(f64::NAN)),
        _ => String::new(),
    }
}

/// What pcb2gcode generates the operation with, or why it cannot (the update's checks).
fn settings(
    data: &PCBOperationData,
    values: &Values,
    group: GroupId,
    method: DrillMethod,
    plate: &Setup,
) -> Result<Map<String, Value>, Reason> {
    let role = role_of(data).unwrap_or("");
    if (role == "outline" || role == "drill") && plate.stock().is_none() {
        return Err(PcbReason::AssignStock.into());
    }
    let mut parameters = Map::new();
    for parameter in PARAMETERS.iter().filter(|parameter| relevant(parameter, group, method)) {
        let value = values.get(parameter.id);
        match parameter.kind {
            ParameterKind::Number { min, max, unit, .. } => {
                let written = text(value);
                let number = parse_number(&written);
                let issue =
                    |kind| Reason::from(ParamIssue { key: ParamKey::Pcb(parameter.id.to_owned()), kind });
                if written.trim().is_empty() || !number.is_finite() {
                    return Err(issue(ParamIssueKind::Required));
                }
                if number < min || number > max {
                    let unit = unit.map(str::to_owned);
                    return Err(issue(ParamIssueKind::OutOfRange { min: Some(min), max: Some(max), unit }));
                }
                parameters.insert(parameter.id.to_owned(), Value::from(number));
            }
            _ => {
                if let Some(value) = value {
                    parameters.insert(parameter.id.to_owned(), value.clone());
                }
            }
        }
    }
    // Separate operations share the KiCad origin; never shift one file on its own.
    parameters.insert("zeroStart".into(), Value::Bool(false));
    Ok(parameters)
}

// ---------------------------------------------------------------------------------------------
// The read side

/// A kept file: its operation's id and revision, its size, and the path and time it was read
/// from. Operation ids are random, so two projects share one only when one is a copy of the
/// other, and a copy kept from the same file at the same time is the same file.
type HashKey = (String, i64, usize, String, u64);

/// How many hashes are kept, the oldest dropped first.
const HASHES_KEPT: usize = 64;

/// SHA-256s of linked operations' files: hashed once per revision, on the first outline after
/// it, not on every outline.
static HASHES: LazyLock<Mutex<VecDeque<(HashKey, String)>>> = LazyLock::new(Default::default);

fn content_hash(operation: &Operation, content: &str, link: &DomainLink) -> String {
    let key = (
        operation.id.clone(),
        operation.revision,
        content.len(),
        link.path.clone(),
        link.modified_at.to_bits(),
    );
    let mut hashes = HASHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, hash)) = hashes.iter().find(|(kept, _)| kept == &key) {
        return hash.clone();
    }
    let hash: String = Sha256::digest(content.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    if hashes.len() >= HASHES_KEPT {
        hashes.pop_front();
    }
    hashes.push_back((key, hash.clone()));
    hash
}

fn param(parameter: &ParameterDefinition, values: &Values, locked: bool) -> OperationParam {
    let value = values.get(parameter.id);
    let (value, unit, choices, min, max) = match parameter.kind {
        ParameterKind::Number { min, max, unit, .. } => {
            (ParamValue::Text(text(value)), unit.map(str::to_owned), Vec::new(), Some(min), Some(max))
        }
        ParameterKind::Boolean { .. } => {
            (ParamValue::Bool(matches!(value, Some(Value::Bool(true)))), None, Vec::new(), None, None)
        }
        ParameterKind::Select { options, .. } => (
            ParamValue::Choice(ChoiceKey::Pcb(text(value))),
            None,
            options
                .iter()
                .map(|option| ParamChoice {
                    value: ChoiceKey::Pcb(option.value.to_owned()),
                    name: None,
                    factory: false,
                    unavailable: None,
                    note: None,
                })
                .collect(),
            None,
            None,
        ),
    };
    OperationParam {
        key: ParamKey::Pcb(parameter.id.to_owned()),
        value,
        unit,
        choices,
        min,
        max,
        note: None,
        locked: locked.then_some(LockReason::NoTool),
        axis: None,
        optional: false,
    }
}

/// The operation's outline with its PCB source and recipe, for a PCB operation.
pub(crate) fn with_pcb(
    mut outline: OperationOutline,
    plate: &Setup,
    operation: &Operation,
    state: &WorkspaceState,
) -> OperationOutline {
    let OperationSource::Pcb(source) = &operation.source else { return outline };
    outline.pcb = Some(pcb_outline(plate, operation, source, state));
    outline
}

fn pcb_outline(
    plate: &Setup,
    operation: &Operation,
    source: &DomainSource,
    state: &WorkspaceState,
) -> PcbOutline {
    let data = working_data(plate, operation, source);
    let role = role_of(&data);
    let method = drill_method(&data);
    let group = operation_group(role).map(group_id);
    let tool = library_tool(state, &data.tool_id);
    let values = effective_values(&data, method, tool, plate);
    let cutting = tool_fields(role, method);
    let missing: Vec<ParamKey> = cutting
        .iter()
        .filter(|key| text(values.get(key.as_str())).trim().is_empty())
        .filter(|key| PARAMETERS.iter().any(|parameter| parameter.id == key.as_str()))
        .map(|key| ParamKey::Pcb(key.clone()))
        .collect();
    let mut params = Vec::new();
    if let Some(group) = group {
        for parameter in PARAMETERS.iter() {
            if parameter.group == group
                && parameter.id != "drillMethod"
                && parameter.method.unwrap_or(method) == method
            {
                params.push(param(
                    parameter,
                    &values,
                    tool.is_none() && cutting.iter().any(|key| key == parameter.id),
                ));
            }
        }
        let side = |id: &str| text(values.get(id));
        let mirrored = matches!(role, Some("back" | "back-mask"))
            || (role == Some("drill") && side("drillSide") == "back")
            || (role == Some("outline") && side("cutSide") == "back");
        if mirrored && let Some(axis) = PARAMETERS.iter().find(|parameter| parameter.id == "mirrorAxis") {
            params.push(param(axis, &values, false));
        }
    }
    let saved_slots = source.nc.as_deref().map(generated_tool_slots).unwrap_or_default();
    let invalid_saved =
        (saved_slots.len() > 1).then(|| multiple_tools_message(&saved_slots, role.unwrap_or("")));
    let ready = settings_ready(&data, &values, group, method, plate);
    let mut generation_error = data.generation_error.clone().or(invalid_saved).map(Reason::from);
    let mut request = None;
    if group.is_some() && tool.is_some() && missing.is_empty() && generation_error.is_none() {
        match ready {
            Ok(parameters) => {
                let up_to_date =
                    generated_recipe(source).is_some_and(|key| key == recipe_key(&data, &values));
                if !up_to_date {
                    request = Some(PcbRequest {
                        files: vec![PcbFile {
                            role: role.unwrap_or("").to_owned(),
                            name: data.file.name.clone(),
                            bytes: data.file.content.as_bytes().into(),
                        }],
                        parameters,
                    });
                }
            }
            Err(reason) => generation_error = Some(reason),
        }
    }
    let content = &data.file.content;
    let drill_file = is_drill_file(&data.file.name, content);
    let kind = operation_kind(&data);
    PcbOutline {
        file_name: data.file.name.clone(),
        file_type: if drill_file { "Excellon" } else { "Gerber" }.to_owned(),
        file_kb: (content.len() as u64).div_ceil(1024).max(1),
        link: data
            .file
            .link
            .as_ref()
            .map(|link| FileLink { path: PathBuf::from(&link.path), modified_at: link.modified_at }),
        sha256: data
            .file
            .link
            .as_ref()
            .map(|link| content_hash(operation, content, link))
            .unwrap_or_default(),
        kind: kind.clone(),
        kinds: operation_kinds(&data.file)
            .iter()
            .map(|value| ParamChoice {
                value: ChoiceKey::Pcb((*value).to_owned()),
                name: Some(operation_kind_label(value).to_owned()),
                factory: false,
                unavailable: None,
                note: None,
            })
            .collect(),
        group: group.is_some(),
        tool: tool.map(|tool| tool.id.clone()),
        recommended_kinds: recommended_kinds(role, method),
        params,
        missing: if tool.is_some() { missing } else { Vec::new() },
        generation_error,
        pending: source.nc.is_none(),
        request,
    }
}

fn settings_ready(
    data: &PCBOperationData,
    values: &Values,
    group: Option<GroupId>,
    method: DrillMethod,
    plate: &Setup,
) -> Result<Map<String, Value>, Reason> {
    match group {
        Some(group) => settings(data, values, group, method, plate),
        None => Err(PcbReason::ChooseOperation.into()),
    }
}

// ---------------------------------------------------------------------------------------------
// The editor's changes

/// The operation's new source, renamed after its file and kind when they changed (`persist`).
fn save(
    plate: &Setup,
    operation: &Operation,
    before: &PCBOperationData,
    data: PCBOperationData,
    nc: Option<String>,
    expected: Option<i64>,
    tools: Option<Vec<(Option<i64>, String)>>,
) -> WorkspaceCommand {
    let name = operation_name(&data);
    let rename = name != operation_name(before);
    let mut commands = vec![WorkspaceCommand::OperationSource {
        setup_id: plate.id.clone(),
        operation_id: operation.id.clone(),
        source: OperationSource::Pcb(DomainSource { data, nc }),
        expected_revision: expected,
    }];
    if rename {
        commands.push(WorkspaceCommand::OperationRename {
            setup_id: plate.id.clone(),
            operation_id: operation.id.clone(),
            name,
        });
    }
    if let Some(tools) = tools {
        commands.push(WorkspaceCommand::OperationTools {
            setup_id: plate.id.clone(),
            operation_id: operation.id.clone(),
            tools,
        });
    }
    match commands.len() {
        1 => commands.remove(0),
        _ => WorkspaceCommand::Batch { commands },
    }
}

fn set(
    state: &WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
    change: &PcbChange,
    expected: Option<i64>,
) -> Result<WorkspaceCommand, Refusal> {
    let (plate, operation, source) = find(state, plate, operation)?;
    current(operation, expected)?;
    let data = working_data(plate, operation, source);
    let role = role_of(&data).map(str::to_owned);
    let method = drill_method(&data);
    let tool = library_tool(state, &data.tool_id);
    let mut next = data.clone();
    // An edit clears a refused generation, so the operation can try again.
    next.generation_error = None;
    let mut pending = false;
    match change {
        PcbChange::Retry => {}
        PcbChange::Value { key, value } => {
            let value = match value {
                ParamValue::Bool(flag) => Value::Bool(*flag),
                ParamValue::Text(text) | ParamValue::Choice(ChoiceKey::Pcb(text)) => {
                    Value::String(text.trim().to_owned())
                }
                ParamValue::Number(number) => Value::String(number_text(*number)),
                ParamValue::Integer(number) => Value::String(number.to_string()),
                ParamValue::Unset
                | ParamValue::Choice(_)
                | ParamValue::Point(_)
                | ParamValue::Edges(_)
                | ParamValue::Apply => {
                    return Err(Refusal::new(PcbReason::NotAValidValue));
                }
            };
            let option = match key {
                ParamKey::Pcb(option) if PARAMETERS.iter().any(|parameter| parameter.id == option) => option,
                _ => return Err(Refusal::new(PcbReason::NotASetting)),
            };
            next.values.insert(option.clone(), value);
        }
        PcbChange::Tool { tool: id, preset } => {
            let chosen = library_tool(state, id).ok_or_else(|| Refusal::new(PcbReason::ToolGone))?;
            if let Some(preset) = preset
                && !chosen.presets.iter().any(|candidate| &candidate.id == preset)
            {
                return Err(Refusal::new(PcbReason::ToolChanged));
            }
            let values = effective_values(&data, method, tool, plate);
            for key in tool_fields(role.as_deref(), method) {
                // Mask depth belongs to the operation, whatever its tool or preset.
                if key == "maskDepth" {
                    continue;
                }
                next.values.remove(&key);
                // Declining the preset keeps the current cutting values; a new tool brings its size.
                let geometry = GEOMETRY_FIELDS.contains(&key.as_str());
                if preset.is_none() && (!geometry || chosen.id == data.tool_id) {
                    next.values.insert(
                        key.clone(),
                        values.get(&key).cloned().unwrap_or(Value::String(String::new())),
                    );
                }
            }
            next.tool_id = chosen.id.clone();
            next.preset_id = preset.clone().unwrap_or_default();
        }
        PcbChange::Kind(kind) => {
            let current_kind = operation_kind(&data);
            if *kind == current_kind {
                return Ok(WorkspaceCommand::Batch { commands: Vec::new() });
            }
            if !kind.is_empty() && !operation_kinds(&data.file).contains(&kind.as_str()) {
                return Err(Refusal::new(PcbReason::FileCannotMake));
            }
            let next_role = if kind == MILL_DRILL { "drill" } else { kind.as_str() };
            let next_method = if kind == MILL_DRILL { "mill" } else { "drill" };
            next.tool_id = String::new();
            next.preset_id = String::new();
            if next_role == "drill" && role.as_deref() == Some("drill") {
                // Another method takes another kind of tool: it waits for one again.
                for key in tool_fields(role.as_deref(), method) {
                    next.values.remove(&key);
                }
                next.values.insert("drillMethod".into(), Value::String(next_method.into()));
            } else {
                next.file.role = next_role.to_owned();
                next.values = Values::new();
                if next_role == "drill" {
                    next.values.insert("drillMethod".into(), Value::String(next_method.into()));
                }
            }
            pending = true;
        }
        PcbChange::File(file) => {
            if !has_accepted_extension(&file.name) {
                return Err(Refusal::new(PcbReason::ChooseGerberOrDrill));
            }
            if file.bytes.len() > LIMITS.input_file {
                return Err(Refusal::new(PcbReason::SourceTooLarge));
            }
            let content = String::from_utf8_lossy(&file.bytes).into_owned();
            let roles = match_inputs(&file.name, &content);
            let detected = match roles.as_slice() {
                [only] => only.as_str(),
                _ => "",
            };
            // Keeping the operation's identity, a file of another type starts over.
            if Some(detected) != role.as_deref() {
                next.values = Values::new();
                next.tool_id = String::new();
                next.preset_id = String::new();
            } else if operation_group(role.as_deref()) == Some(OperationGroup::Drilling)
                && !data.tool_id.is_empty()
            {
                // Whatever sizes the new file has, the chosen tool keeps the method it was chosen for.
                let kept = match method {
                    DrillMethod::Drill => "drill",
                    DrillMethod::Mill => "mill",
                };
                next.values.insert("drillMethod".into(), Value::String(kept.into()));
            }
            next.file.name = file.name.clone();
            next.file.content = content;
            next.file.role = detected.to_owned();
            next.file.link = file.link.as_ref().map(domain_link);
            if data_bytes(&next) > OPERATION_DATA_BYTES {
                return Err(Refusal::new(PcbReason::TooLargeToKeep { name: file.name.clone() }));
            }
            pending = next.tool_id.is_empty();
        }
    }
    // A new source or type that needs a tool first is kept as a pending operation.
    let nc = if pending { None } else { source.nc.clone() };
    Ok(save(plate, operation, &source.data, next, nc, expected, None))
}

/// What pcb2gcode made at `expected`: the program, saved with the recipe it was made from and
/// its one tool; or the operation stays pending with why (`update` and `reject`).
fn generated(
    state: &WorkspaceState,
    plate: &SetupId,
    operation: &OperationId,
    expected: i64,
    result: Result<&str, &String>,
) -> Result<WorkspaceCommand, Refusal> {
    let (plate, operation, source) = find(state, plate, operation)?;
    current(operation, Some(expected))?;
    let data = working_data(plate, operation, source);
    let role = role_of(&data).unwrap_or("").to_owned();
    let refused = |data: &PCBOperationData, reason: String| {
        let mut blocked = data.clone();
        blocked.generation_error = Some(reason);
        save(plate, operation, &source.data, blocked, None, Some(expected), None)
    };
    let nc = match result {
        Ok(nc) => nc,
        Err(reason) => return Ok(refused(&data, reason.clone())),
    };
    let slots = generated_tool_slots(nc);
    if slots.len() > 1 {
        return Ok(refused(&data, multiple_tools_message(&slots, &role)));
    }
    let method = drill_method(&data);
    let tool = library_tool(state, &data.tool_id);
    let values = effective_values(&data, method, tool, plate);
    let mut sent = data.clone();
    sent.generated_values = Some(values);
    sent.generation_error = None;
    let slot = slots.first().and_then(|slot| slot.parse::<i64>().ok());
    let tools = (!data.tool_id.is_empty()).then(|| vec![(slot, data.tool_id.clone())]);
    Ok(save(plate, operation, &source.data, sent, Some(nc.to_owned()), Some(expected), tools))
}
