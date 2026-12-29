//! PCB (P23): the PCB dialog, the PCB operation editor, its tool chooser and Settings › PCB.

use openspindle_app::{
    AppState, Command, Dialog, LinkedFile, PcbCmd, PickMode, ShellCmd, availability, pcb_operation_editable,
};
use openspindle_ports::ChoiceKey;
use openspindle_ports::host::PcbState;
use openspindle_ports::{
    Edit, OperationId, OperationOutline, ParamKey, ParamValue, PcbChange, PcbOutline, SetupId, SetupOutline,
};

use super::param_words::{choice_label, param_label};
use super::reason_words::{lock_text, reason_text};
use super::{action, cancel, close, inspector_tools};
use crate::IconId;
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AlertVariantVm, AlertVm, EmptyVm, FieldKindVm, FieldVm, LoadingVm, NumberFieldVm, NumberTarget,
    PcbParamTarget, PcbPresetStepVm, PcbSettingsVm, PcbToolRowVm, PcbToolVm, PcbVm, ReadingVm, SelectFieldVm,
    ToggleVm,
};

const PATHS_HINT: &str = "A suppressed path is left out of the program.";

pub(super) fn dialog(state: &AppState, plate: Option<&SetupId>) -> PcbVm {
    let outline = &state.workspace.outline;
    let target = plate.and_then(|id| outline.setup(id)).or_else(|| outline.selected_setup());
    let plate = target.map(|plate| plate.id.clone());
    let drop = Command::Pcb(PcbCmd::Files { setup: plate.clone(), paths: Some(Vec::new()) });
    let back = plate.clone().map(|plate| {
        action(state, "Back", Command::Shell(ShellCmd::OpenDialog(Dialog::AddOperation(plate))))
            .with_icon(crate::IconId::ArrowLeft)
    });
    PcbVm {
        title: "PCB",
        back,
        choose: action(
            state,
            "Choose Files",
            Command::Pcb(PcbCmd::Files { setup: plate.clone(), paths: None }),
        ),
        kicad: action(state, "Import from KiCad", Command::Pcb(PcbCmd::Kicad { setup: plate.clone() })),
        drop: "Drop Gerber and drill files or a KiCad board here",
        error: state.pcb.error.as_ref().map(reason_text),
        accepts_drop: availability(state, &drop).allowed,
        setup: plate,
        close: close(state),
    }
}

// ---------------------------------------------------------------------------------------------
// The operation editor

/// A PCB operation's part of its inspector: what is wrong with it, its fields and the work under
/// way.
pub(super) struct PcbParts {
    pub alerts: Vec<AlertVm>,
    pub fields: Vec<FieldVm>,
    pub updating: Option<LoadingVm>,
}

/// The parts of `operation`, the selected operation, when it is a PCB operation.
pub(super) fn inspector(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
) -> Option<PcbParts> {
    operation.pcb.as_ref().map(|pcb| parts(state, plate, operation, pcb))
}

fn parts(state: &AppState, plate: &SetupOutline, operation: &OperationOutline, pcb: &PcbOutline) -> PcbParts {
    let set = |change: PcbChange| {
        Command::Edit(Edit::PcbSet {
            setup: plate.id.clone(),
            operation: operation.id.clone(),
            change,
            expected_revision: Some(operation.revision),
        })
    };
    let mut alerts = Vec::new();
    let status = state.pcb.status.as_ref();
    if let Some(status) = status.filter(|status| status.state != PcbState::Ready) {
        let choose = action(state, "Select pcb2gcode", Command::Pcb(PcbCmd::ChooseExecutable));
        let check = action(state, "Check Again", Command::Pcb(PcbCmd::CheckAgain));
        let converter = warning(status.message.clone(), None).with_actions(vec![choose, check]);
        alerts.push(converter);
    }
    let failed = state.pcb.failed.get(&operation.id).map(|(_, problem)| problem);
    let error = failed.or(pcb.generation_error.as_ref());
    if let Some(problem) = error {
        alerts
            .push(warning(reason_text(problem), Some(action(state, "Retry", Command::Pcb(PcbCmd::Convert)))));
    }
    let file = file(state, operation, pcb);
    alerts.extend(file.1);
    let kinds = pcb
        .kinds
        .iter()
        .map(|kind| action(state, choice_label(kind), set(PcbChange::Kind(pcb_value(&kind.value)))))
        .collect();
    let kind = pcb.kinds.iter().position(|kind| pcb_value(&kind.value) == pcb.kind);
    let kind = SelectFieldVm::new("Type", kinds, kind).with_placeholder("Select Type");
    let mut fields: Vec<FieldVm> = paths(state, plate, operation).into_iter().collect();
    fields.push(FieldVm::new(FieldKindVm::Reading(file.0)));
    fields.push(FieldVm::new(FieldKindVm::Select(kind)));
    if pcb.group {
        let editable = pcb_operation_editable(state, &operation.id);
        let (settings, missing) = settings_rows(state, plate, operation, pcb, &editable.into());
        alerts.extend(missing);
        fields.extend(settings);
    }
    let updating =
        state.pcb.converting.as_ref().is_some_and(|converting| converting.operation == operation.id);
    PcbParts { alerts, fields, updating: updating.then(|| LoadingVm::new("Updating toolpath…")) }
}

/// A warning about the operation (`Alert variant="warning"` led by `CircleAlert`), with its action.
fn warning(text: String, action: Option<ActionVm>) -> AlertVm {
    AlertVm {
        variant: AlertVariantVm::Warning,
        icon: Some(IconId::CircleAlert),
        title: None,
        description: Some(text),
        action,
        ..AlertVm::default()
    }
}

/// Paths: how many run, with Pick Paths, Invert and Run All at its end.
fn paths(state: &AppState, plate: &SetupOutline, operation: &OperationOutline) -> Option<FieldVm> {
    let data = state.toolpaths.get(&plate.id)?.ready()?;
    let parts = data.parts.iter().find(|parts| parts.operation == operation.id)?;
    let count = parts.points.len();
    if count == 0 {
        return None;
    }
    let running = parts.suppressed.iter().filter(|suppressed| !**suppressed).count();
    let summary = match () {
        _ if operation.suppressed => format!("0 of {count}"),
        _ => format!("{running} of {count}"),
    };
    let suppress = |points: Vec<[f64; 2]>| {
        Command::Edit(Edit::OperationSuppressParts {
            setup: plate.id.clone(),
            operation: operation.id.clone(),
            points,
        })
    };
    // The paths that run now are left out instead; points that match none stay.
    let mut inverted: Vec<[f64; 2]> = parts
        .points
        .iter()
        .zip(&parts.suppressed)
        .filter(|(_, suppressed)| !**suppressed)
        .map(|(point, _)| *point)
        .collect();
    inverted.extend(parts.unmatched.iter().copied());
    let mut run_all = action(state, "Run All", suppress(Vec::new())).with_icon(IconId::Play);
    if operation.suppressed_parts.is_empty() {
        run_all.availability = Availability { allowed: false, ..Availability::allowed() };
    }
    let mode = PickMode::Paths { setup: plate.id.clone(), operation: operation.id.clone() };
    let pick = super::picking::button(state, mode, "Pick Paths", None);
    let invert = action(state, "Invert", suppress(inverted)).with_icon(IconId::ArrowLeftRight);
    let reading = ReadingVm::new("Paths", summary, "").with_hint(PATHS_HINT);
    Some(FieldVm::new(FieldKindVm::Reading(reading)).with_end(pick).with_end(invert).with_end(run_all))
}

/// The file `linked` says of `operation` on disk, once it is checked.
fn linked<'a>(state: &'a AppState, operation: &OperationOutline) -> Option<&'a LinkedFile> {
    state.pcb.linked.as_ref().filter(|((id, ..), _)| id == &operation.id).map(|(_, linked)| linked)
}

/// The kept file's name and type, and a warning when the file on disk changed or is gone.
fn file(state: &AppState, operation: &OperationOutline, pcb: &PcbOutline) -> (ReadingVm, Option<AlertVm>) {
    let status = match (&pcb.link, linked(state, operation)) {
        (Some(_), Some(LinkedFile::Changed(_))) => Some("Changed on disk.".to_owned()),
        (Some(_), Some(LinkedFile::Missing)) => Some("No longer found on disk.".to_owned()),
        (Some(_), Some(LinkedFile::Unreadable(reason))) => {
            Some(format!("Cannot read the file on disk: {reason}"))
        }
        _ => None,
    };
    let problem = state
        .pcb
        .source_error
        .as_ref()
        .filter(|(id, _)| id == &operation.id)
        .map(|(_, problem)| reason_text(problem));
    let reading =
        ReadingVm::new("File", format!("{} · {} · {} KB", pcb.file_name, pcb.file_type, pcb.file_kb), "");
    (reading, problem.or(status).map(|text| warning(text, None)))
}

/// A PCB operation's Replace file, and Update where its linked file changed on disk, named for
/// the operation `label` they are on; None for any other operation.
pub(super) fn file_actions(
    state: &AppState,
    plate: &SetupId,
    operation: &OperationOutline,
    label: &str,
) -> Option<(ActionVm, Option<ActionVm>)> {
    operation.pcb.as_ref()?;
    let (plate, id) = (plate.clone(), operation.id.clone());
    let update = matches!(linked(state, operation), Some(LinkedFile::Changed(_))).then(|| {
        let command = Command::Pcb(PcbCmd::UpdateLinked { setup: plate.clone(), operation: id.clone() });
        action(state, format!("Update {label} from File"), command).with_icon(IconId::RefreshCw)
    });
    let replace = Command::Pcb(PcbCmd::Replace { setup: plate, operation: id, path: None });
    let replace = action(state, format!("Replace File of {label}"), replace).with_icon(IconId::FileUp);
    Some((replace, update))
}

/// Tool and the operation's settings as rows, and the alert for the cutting values it still
/// needs.
fn settings_rows(
    state: &AppState,
    plate: &SetupOutline,
    operation: &OperationOutline,
    pcb: &PcbOutline,
    editable: &Availability,
) -> (Vec<FieldVm>, Option<AlertVm>) {
    let tool =
        pcb.tool.as_ref().and_then(|id| state.workspace.outline.tools.iter().find(|tool| &tool.id == id));
    let choose =
        Command::Pcb(PcbCmd::ChooseTool { setup: plate.id.clone(), operation: operation.id.clone() });
    let choose = action(state, "Select Tool", choose);
    let missing = (!pcb.missing.is_empty()).then(|| {
        let missing: Vec<&str> = pcb.missing.iter().map(param_label).collect();
        warning(format!("Enter the missing cutting values: {}.", missing.join(", ")), None)
    });
    let set = |key: &ParamKey, value: ParamValue| {
        Command::Edit(Edit::PcbSet {
            setup: plate.id.clone(),
            operation: operation.id.clone(),
            change: PcbChange::Value { key: key.clone(), value },
            expected_revision: Some(operation.revision),
        })
    };
    let mut params: Vec<(ParamKey, FieldVm)> = pcb
        .params
        .iter()
        .map(|each| (each.key.clone(), param(plate, operation, each, editable, &set)))
        .collect();
    let mirror = params
        .iter()
        .position(|(key, _)| *key == ParamKey::Pcb("mirrorAxis".to_owned()))
        .map(|at| params.remove(at));
    let card = inspector_tools::card(tool, "Select Tool", None, choose);
    let mut fields = vec![FieldVm::new(FieldKindVm::Tool { label: "Tool".to_owned(), card })];
    fields.extend(params.into_iter().map(|(_, field)| field));
    fields.extend(mirror.map(|(_, field)| field));
    (fields, missing)
}

/// A setting as its row shows it: changeable while edits are allowed and it is not locked, its
/// lock's reason first.
fn param(
    plate: &SetupOutline,
    operation: &OperationOutline,
    param: &openspindle_ports::OperationParam,
    editable: &Availability,
    set: &impl Fn(&ParamKey, ParamValue) -> Command,
) -> FieldVm {
    let availability = match &param.locked {
        Some(reason) => Availability::unavailable(lock_text(reason)),
        None => editable.clone(),
    };
    // A number, None while missing, whole when it was written without decimals.
    let number = |value: Option<f64>, whole: bool| {
        let target = PcbParamTarget {
            setup: plate.id.clone(),
            operation: operation.id.clone(),
            revision: operation.revision,
            key: param.key.clone(),
        };
        let field = NumberFieldVm::new(param_label(&param.key).to_owned(), value, NumberTarget::Pcb(target))
            .with_key(param.key.text())
            .with_unit(param.unit.clone())
            .whole(whole)
            .optional(true)
            .with_availability(availability.clone());
        FieldKindVm::Number(field)
    };
    let kind = match &param.value {
        ParamValue::Bool(on) => {
            let action = ActionVm::new(
                param_label(&param.key).to_owned(),
                set(&param.key, ParamValue::Bool(!on)),
                availability,
            );
            FieldKindVm::Check(ToggleVm {
                label: param_label(&param.key).to_owned(),
                on: Some(*on),
                action,
                hint: None,
            })
        }
        ParamValue::Choice(value) => {
            let options = param
                .choices
                .iter()
                .map(|choice| {
                    let command = set(&param.key, ParamValue::Choice(choice.value.clone()));
                    ActionVm::new(choice_label(choice), command, availability.clone())
                })
                .collect();
            let selected = param.choices.iter().position(|choice| &choice.value == value);
            FieldKindVm::Select(SelectFieldVm::new(param_label(&param.key).to_owned(), options, selected))
        }
        ParamValue::Text(text) => number(text.trim().parse().ok(), !text.contains('.')),
        ParamValue::Number(value) => number(Some(*value), false),
        ParamValue::Integer(value) => number(Some(*value as f64), true),
        _ => number(None, false),
    };
    FieldVm::new(kind)
}

// ---------------------------------------------------------------------------------------------
// The tool chooser

pub(super) fn tool_dialog(state: &AppState, plate: &SetupId, operation: &OperationId) -> PcbToolVm {
    let outline = &state.workspace.outline;
    let found = outline.setup(plate);
    let target = found.and_then(|plate| plate.operations.iter().find(|candidate| &candidate.id == operation));
    let pcb = target.and_then(|operation| operation.pcb.as_ref());
    let material =
        found.and_then(|plate| plate.stock.as_ref()).and_then(|stock| stock.physical_material.clone());
    let recommended = pcb.map(|pcb| pcb.recommended_kinds.clone()).unwrap_or_default();
    let revision = target.map_or(0, |operation| operation.revision);
    let close = close(state);
    let choose = |tool: &str| {
        Command::Edit(Edit::PcbSet {
            setup: plate.clone(),
            operation: operation.clone(),
            change: PcbChange::Tool { tool: tool.to_owned(), preset: None },
            expected_revision: Some(revision),
        })
    };
    let selected = pcb.and_then(|pcb| pcb.tool.as_deref());
    let mut tools: Vec<(bool, PcbToolRowVm)> = outline
        .tools
        .iter()
        .filter(|tool| tool.probe.is_none())
        .map(|tool| {
            let suggested = suggested_preset(tool, material.as_deref());
            let recommended = recommended.iter().any(|kind| normalized(kind) == normalized(tool.kind.name()));
            // Without presets there is nothing to ask: a click sets it.
            let choose = tool
                .presets
                .is_empty()
                .then(|| action(state, tool.name.clone(), choose(&tool.id)).then(close.command.clone()));
            let mut card = inspector_tools::shown(tool, None);
            card.action = choose;
            card.selected = selected == Some(tool.id.as_str());
            let row = PcbToolRowVm {
                id: tool.id.clone(),
                card,
                presets: tool.presets.iter().map(|preset| (preset.id.clone(), preset.name.clone())).collect(),
                suggested: suggested.and_then(|id| tool.presets.iter().position(|preset| preset.id == id)),
            };
            (recommended, row)
        })
        .collect();
    // The kinds the operation usually takes first; any tool can still be chosen.
    tools.sort_by_key(|(recommended, _)| !recommended);
    let tools: Vec<PcbToolRowVm> = tools.into_iter().map(|(_, row)| row).collect();
    PcbToolVm {
        title: "Select Tool",
        setup: plate.clone(),
        operation: operation.clone(),
        revision,
        empty: tools.is_empty().then(|| EmptyVm::new("The tool library has no tools.")),
        tools,
        material,
        preset: PcbPresetStepVm {
            title: "Cutting Preset",
            label: "Cutting Preset",
            hint: "Applying a preset sets the operation's spindle speed, feeds and depths.",
            none: "Select Preset",
            keep: "Keep Current Values",
            apply: "Apply Preset",
            choose_first: "Select a preset first.",
        },
        availability: availability(state, &choose("")).into(),
        cancel: cancel(state),
        close,
    }
}

/// Lower case, `-` and `_` as spaces, runs of whitespace as one.
fn normalized(text: &str) -> String {
    text.to_lowercase().replace(['-', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A preset named PCB, else one for the stock's material (`preferredPreset`).
fn suggested_preset(tool: &openspindle_ports::Tool, material: Option<&str>) -> Option<String> {
    let names_pcb = |name: &str| {
        name.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| word == "pcb")
    };
    if let Some(preset) = tool.presets.iter().find(|preset| names_pcb(&preset.name)) {
        return Some(preset.id.clone());
    }
    let material = normalized(material?);
    if material.is_empty() {
        return None;
    }
    tool.presets
        .iter()
        .find(|preset| {
            normalized(&preset.name) == material
                || normalized(preset.material.as_deref().unwrap_or("")) == material
        })
        .map(|preset| preset.id.clone())
}

// ---------------------------------------------------------------------------------------------
// Settings › PCB

pub(super) fn settings(state: &AppState) -> PcbSettingsVm {
    let pcb = &state.pcb;
    let status = pcb.status.as_ref();
    let executable = status.and_then(|status| status.executable.clone());
    let ready = status.filter(|status| status.state == PcbState::Ready && !pcb.checking);
    let notice = status
        .filter(|status| status.state != PcbState::Ready && !pcb.checking)
        .map(|status| status.message.clone());
    PcbSettingsVm {
        label: "pcb2gcode Executable",
        placeholder: "Automatic",
        choose: action(state, "Select Executable", Command::Pcb(PcbCmd::ChooseExecutable))
            .with_icon(IconId::FolderOpen),
        clear: executable
            .is_some()
            .then(|| action(state, "Clear", Command::Pcb(PcbCmd::SetExecutable(None))).with_icon(IconId::X)),
        executable: executable.unwrap_or_default(),
        version: ready.map(|status| crate::vm::ReadingVm::new("Version", status.message.clone(), "")),
        check: (ready.is_none()).then(|| action(state, "Check Again", Command::Pcb(PcbCmd::CheckAgain))),
        notice,
        error: pcb.settings_error.clone(),
    }
}

/// A PCB choice's value, as pcb2gcode takes it.
fn pcb_value(choice: &ChoiceKey) -> String {
    match choice {
        ChoiceKey::Pcb(value) => value.clone(),
        _ => String::new(),
    }
}
