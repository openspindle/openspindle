//! Anchors (P11): the Device Anchors card with its form and write confirmation, Save as anchor on
//! the Job page and its dialog.

use openspindle_app::{
    AnchorChange, AppState, Command, DeviceCmd, Dialog, JobCmd, MachineCmd, ShellCmd, anchor_changes,
    availability, device_machine_models,
};
use openspindle_ports::composition::ModelEdit;
use openspindle_ports::host::MachineOutline;
use openspindle_ports::{
    AnchorConfiguration, AnchorNotes, AnchorPosition, Axis, MachineAnchor, SetupId, WriteAnchorsRequest,
};

use super::{action, cancel, card_header};
use crate::format::{axis_letter, measurement};
use crate::icon::IconId;
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AddedAnchorsVm, AlertVm, AnchorDraftTarget, AnchorFieldsVm, AnchorFormVm, AnchorsVm,
    AxesFieldVm, BedOffsetTarget, CellVm, ColumnWidth, FieldGroupVm, FieldKindVm, LoadingVm, ModelField,
    ModelFieldTarget, ModelPlace, NumberFieldVm, NumberTarget, ReadingVm, SaveAnchorVm, SaveAsAnchorVm,
    SelectFieldVm, Severity, StatusVm, TableColumnVm, TableRowVm, TableVm, TextFieldVm, TextTarget, ToggleVm,
    WriteAnchorsVm, model_edit,
};

pub(super) fn vm(state: &AppState) -> AnchorsVm {
    let snapshot = &state.machine.snapshot;
    let anchors = &snapshot.anchors;
    let read = anchors.value.as_ref();
    let reading = anchors.reading || state.anchors.reading;
    let source = match (state.anchors.writing, reading) {
        (true, _) => Some("Writing…"),
        (false, true) => Some("Reading…"),
        (false, false) => None,
    };
    // A connected machine that stores no anchors has none to read or write.
    let stores = snapshot.features.as_ref().is_none_or(|features| features.anchors);
    let device = snapshot.connection.device.as_ref().map(|device| device.machine_id());
    // The machine models the connected machine's setups are on: the user's own, which its reads
    // edit, and one that comes with the app, which they leave as it is.
    let models = device
        .as_deref()
        .map(|device| device_machine_models(&state.workspace.outline, device))
        .unwrap_or_default();
    let machines = state.libraries.profile_outline.as_deref().map(|outline| outline.machines.as_slice());
    let machine = models.iter().find_map(|id| machines?.iter().find(|machine| machine.model == *id));
    let list = state.model_library.list.as_deref().unwrap_or_default();
    let built_in =
        models.iter().find_map(|id| list.iter().find(|listed| listed.model.id == *id && listed.bundled));
    let notice = built_in.filter(|_| stores).map(|model| {
        let text = format!(
            "The setup's machine is the built-in {}, which keeps no anchors you add: set the setup up on a machine model of your own to add them.",
            model.name
        );
        let alert = AlertVm::of(Severity::Info, None, Some(text));
        alert.with_actions(super::design_inspector::copy_model(state, model).into_iter().collect())
    });
    let mut header = card_header("Anchors");
    if let Some(source) = source {
        header = header.with_status(StatusVm::Loading(LoadingVm::new(source)));
    }
    let edit = read.filter(|_| stores).map(|_| edit(state));
    for action in edit.into_iter().chain([probe(state)]).chain(stores.then(|| read_action(state))) {
        header = header.with_action(action);
    }
    AnchorsVm {
        header,
        table: read.map(table).filter(|table| !table.rows.is_empty()),
        form: read.zip(state.anchors.editing.as_ref()).map(|(read, drafts)| form(state, read, drafts)),
        notice,
        bed_offset: machine.map(|machine| bed_offset_fields(state, machine)),
        added: machine.zip(device.as_deref()).map(|(machine, device)| added_anchors(state, device, machine)),
        error: anchors.error.as_deref().map(error_text),
    }
}

/// Why Cancel waits in Save as anchor's dialog.
const WRITING: &str = "Wait for the anchors to be written.";

/// Edit: as the app allows editing (as writing, once read, not while it is open).
fn edit(state: &AppState) -> ActionVm {
    action(state, "Edit", Command::Device(DeviceCmd::AnchorsEdit(true))).with_icon(IconId::PencilLine)
}

/// Probe anchor, refused with the reason the workspace gives when it cannot make the setup.
fn probe(state: &AppState) -> ActionVm {
    action(state, "Probe Anchor", Command::Device(DeviceCmd::ProbeAnchor)).with_icon(IconId::Crosshair)
}

fn read_action(state: &AppState) -> ActionVm {
    let command = Command::Machine(MachineCmd::ReadAnchors);
    action(state, "Read Anchors", command).with_icon(IconId::Waypoints)
}

/// The anchors with their machine positions, as the adapter reads them.
fn table(read: &AnchorConfiguration) -> TableVm {
    let columns = vec![
        TableColumnVm::new("Anchor"),
        TableColumnVm::new("Machine X").at_end().with_width(ColumnWidth::Fit),
        TableColumnVm::new("Machine Y").at_end().with_width(ColumnWidth::Fit),
    ];
    let mm = |value: f64| CellVm::Numeric(format!("{} mm", measurement(value)));
    let rows = read
        .anchors
        .iter()
        .map(|anchor| {
            let cells = vec![CellVm::Text(anchor.name.clone()), mm(anchor.x), mm(anchor.y)];
            TableRowVm::new(anchor.id.clone(), cells)
        })
        .collect();
    TableVm { columns, rows }
}

/// The positions being edited: typed, or taken from where the machine is.
fn form(
    state: &AppState,
    read: &AnchorConfiguration,
    drafts: &std::collections::BTreeMap<String, [f64; 2]>,
) -> AnchorFormVm {
    let writing = state.anchors.writing;
    let here = state
        .machine
        .snapshot
        .telemetry
        .as_ref()
        .and_then(|telemetry| telemetry.machine.as_ref())
        .map(|position| [micrometre(position.x), micrometre(position.y)]);
    let positions: Vec<AnchorPosition> = read
        .anchors
        .iter()
        .map(|anchor| {
            let [x, y] = drafts.get(&anchor.id).copied().unwrap_or([anchor.x, anchor.y]);
            AnchorPosition { id: anchor.id.clone(), x, y }
        })
        .collect();
    let anchors = read
        .anchors
        .iter()
        .zip(&positions)
        .map(|(anchor, position)| {
            let label = "Use Position";
            let take = here.unwrap_or([position.x, position.y]);
            let command = Command::Device(DeviceCmd::AnchorDraft { id: anchor.id.clone(), position: take });
            let mut locate = action(state, label, command).with_icon(IconId::LocateFixed);
            if locate.availability.allowed && here.is_none() {
                locate.availability = Availability::unavailable("The machine's position is not known.");
            }
            let position = [position.x, position.y];
            let fields = [Axis::X, Axis::Y]
                .into_iter()
                .map(|axis| {
                    let index = axis.index();
                    let target = AnchorDraftTarget { id: anchor.id.clone(), position, index };
                    let label = format!("{} machine {}", anchor.name, axis_letter(axis));
                    NumberFieldVm::new(label, Some(position[index]), NumberTarget::AnchorDraft(target))
                        .with_key(axis_letter(axis))
                        .with_axis(Some(axis))
                        .with_unit(Some(UNIT))
                        .locked(writing.then_some(WRITING))
                })
                .collect();
            AnchorFieldsVm {
                id: anchor.id.clone(),
                position: AxesFieldVm {
                    label: anchor.name.clone(),
                    hint: Some("Machine coordinates, as the machine stores them.".to_owned()),
                    fields,
                },
                locate,
            }
        })
        .collect();
    let request = WriteAnchorsRequest { anchors: positions };
    let write =
        action(state, "Write Anchors", Command::Shell(ShellCmd::OpenDialog(Dialog::WriteAnchors(request))));
    let cancel = action(state, "Cancel", Command::Device(DeviceCmd::AnchorsEdit(false)));
    AnchorFormVm { anchors, cancel, write }
}

/// Bed offset X and Y: where the machine model's bed sits from where its machine definition places it, each an
/// edit of the model, which the setups on it follow.
fn bed_offset_fields(state: &AppState, machine: &MachineOutline) -> AxesFieldVm {
    let fields = [Axis::X, Axis::Y]
        .into_iter()
        .map(|axis| {
            let target = BedOffsetTarget {
                model: machine.model.clone(),
                bed: machine.bed.clone(),
                origin: machine.bed_origin,
                axis,
            };
            let edit = ModelEdit::Offset {
                node: machine.bed.clone(),
                axis,
                value: machine.bed_origin[axis.index()],
            };
            let allowed = availability(state, &model_edit(&machine.model, edit));
            NumberFieldVm::new(
                format!("Bed Offset {}", axis_letter(axis)),
                Some(machine.bed_offset[axis.index()]),
                NumberTarget::BedOffset(Box::new(target)),
            )
            .with_key(axis_letter(axis))
            .with_axis(Some(axis))
            .with_unit(Some(UNIT))
            .with_availability(allowed.into())
        })
        .collect();
    AxesFieldVm { label: "Bed Offset".to_owned(), hint: Some(BED_OFFSET_HINT.to_owned()), fields }
}

/// What the anchors the user added are.
const ADDED_HINT: &str =
    "Points of your own on the machine, such as a jig's corner, kept from the machine's first anchor.";

/// How far an added anchor may be from the first anchor, mm.
const OFFSET_LIMIT: f64 = 10_000.0;

/// Where the machine (`device`, its machine id) is from its first anchor, mm, or why it is not
/// known: its position must be known, and a setup on it must know the anchor.
fn here(state: &AppState, device: &str) -> Result<[f64; 2], &'static str> {
    let snapshot = &state.machine.snapshot;
    let machine = snapshot.telemetry.as_ref().and_then(|telemetry| telemetry.machine.as_ref());
    let first = state
        .workspace
        .outline
        .setups
        .iter()
        .filter(|plate| plate.assembly.device_id.as_deref() == Some(device))
        .find_map(|plate| plate.assembly.anchors.first());
    match (machine, first) {
        (Some(machine), Some(first)) => {
            let micrometre = |value: f64| (value * 1000.0).round() / 1000.0 + 0.0;
            Ok([
                micrometre(machine.x - first.machine_position[0]),
                micrometre(machine.y - first.machine_position[1]),
            ])
        }
        _ => Err("Position unknown."),
    }
}

/// The anchors the user added to the machine model of the machine `device`'s setups, each a point
/// of its table: its name and X and Y from the first anchor, Use Position and Remove; Add Anchor
/// adds one at the first anchor.
fn added_anchors(state: &AppState, device: &str, machine: &MachineOutline) -> AddedAnchorsVm {
    let model = &machine.model;
    let table = &machine.table;
    let edit = |edit: ModelEdit| model_edit(model, edit);
    let add = action(state, "Add Anchor", edit(ModelEdit::AddPoint { node: table.clone() }))
        .with_icon(IconId::Plus);
    let first = machine.anchors.first().cloned().unwrap_or_default();
    let here = here(state, device);
    let field =
        |field: ModelField| ModelFieldTarget { model: model.clone(), place: ModelPlace::Library, field };
    let rows = machine
        .added_anchors
        .iter()
        .map(|anchor| {
            let offset = |axis: Axis| {
                let target = field(ModelField::PointAt(table.clone(), anchor.id.clone(), axis));
                NumberFieldVm::new(
                    format!("{} {} from {first}", anchor.name, axis_letter(axis)),
                    Some(anchor.offset[axis.index()]),
                    NumberTarget::Model(target),
                )
                .with_axis(Some(axis))
                .with_unit(Some(UNIT))
                .with_range(Some((-OFFSET_LIMIT, OFFSET_LIMIT)))
            };
            let name = TextFieldVm::new(
                "Anchor Name",
                anchor.name.clone(),
                TextTarget::Model(field(ModelField::PointName(table.clone(), anchor.id.clone()))),
            );
            let cells = vec![
                CellVm::Control(FieldKindVm::Text(name)),
                CellVm::Control(FieldKindVm::Number(offset(Axis::X))),
                CellVm::Control(FieldKindVm::Number(offset(Axis::Y))),
            ];
            let placed = |[x, y]: [f64; 2]| {
                edit(ModelEdit::MovePoint { node: table.clone(), id: anchor.id.clone(), at: [x, y, 0.0] })
            };
            let label = "Use Position";
            let mut locate = action(state, label, placed(here.unwrap_or(anchor.offset)));
            if let Err(reason) = here {
                locate.availability = Availability::unavailable(reason);
            }
            let remove = action(
                state,
                "Remove Anchor",
                edit(ModelEdit::RemovePoint { node: table.clone(), id: anchor.id.clone() }),
            )
            .with_icon(IconId::X);
            TableRowVm::new(anchor.id.clone(), cells)
                .with_action(locate.with_icon(IconId::LocateFixed))
                .with_action(remove)
        })
        .collect();
    let columns = vec![
        TableColumnVm::new(""),
        TableColumnVm::new("").with_width(ColumnWidth::Fit),
        TableColumnVm::new("").with_width(ColumnWidth::Fit),
    ];
    AddedAnchorsVm {
        legend: FieldGroupVm::titled("Added Anchors", Vec::new()).with_hint(ADDED_HINT).with_action(add),
        table: TableVm { columns, rows },
    }
}

/// What the bed offset is.
const BED_OFFSET_HINT: &str = "Shifts the machine model's bed in the 3D view only.";

/// The unit of the anchors' fields.
const UNIT: &str = "mm";

/// A read's error as the card words it.
fn error_text(error: &str) -> String {
    match error.starts_with("Timed out reading firmware") {
        true => "Reading machine anchors timed out.".to_owned(),
        false => error.to_owned(),
    }
}

/// Each machine coordinate that `to` changes, to the micrometre: "Anchor 1 X", "a → b".
fn changes(anchors: &[MachineAnchor], to: &[AnchorPosition]) -> Vec<ReadingVm> {
    anchor_changes(anchors, to)
        .into_iter()
        .map(|AnchorChange { anchor, axis, from, to }| {
            ReadingVm::new(
                format!("{anchor} {axis}"),
                format!("{} mm → {} mm", measurement(from), measurement(to)),
                "",
            )
        })
        .collect()
}

/// "Write Anchors" for `request`.
pub(super) fn write_dialog(state: &AppState, request: &WriteAnchorsRequest) -> WriteAnchorsVm {
    let read = state.machine.snapshot.anchors.value.as_ref();
    let anchors = read.map(|read| read.anchors.as_slice()).unwrap_or_default();
    WriteAnchorsVm {
        title: "Write Anchors",
        columns: ["Anchor", "Machine"],
        changes: changes(anchors, &request.anchors),
        cancel: cancel(state),
        write: action(state, "Write Anchors", Command::Machine(MachineCmd::WriteAnchors(request.clone()))),
    }
}

/// Save as anchor, once a 3D probing of the setup this app ran found its corner or centre.
pub(super) fn job(state: &AppState) -> SaveAnchorVm {
    let snapshot = &state.machine.snapshot;
    let stores = snapshot.features.as_ref().is_some_and(|features| features.anchors);
    let read = snapshot.anchors.value.as_ref().is_some_and(|read| !read.anchors.is_empty());
    let Some((plate, position)) = state.anchors.found.clone().filter(|_| stores && read) else {
        return SaveAnchorVm { action: None };
    };
    let open = Command::Shell(ShellCmd::OpenDialog(Dialog::SaveAsAnchor { setup: plate, position }));
    let save = action(state, "Save as Anchor", open);
    SaveAnchorVm { action: Some(save) }
}

/// "Save as Anchor": which of the machine's anchors the position is kept as (whether the
/// others move with the first), and what changes, as the workspace moves them.
pub(super) fn dialog(state: &AppState, plate: &SetupId, position: [f64; 2]) -> SaveAsAnchorVm {
    let live: &[MachineAnchor] =
        state.machine.snapshot.anchors.value.as_ref().map(|read| read.anchors.as_slice()).unwrap_or_default();
    let save = &state.anchors.save;
    let mine = save.dialog.as_ref() == Some(&(plate.clone(), position));
    let choice = save.choice.as_deref().filter(|_| mine);
    let follow = save.follow.filter(|_| mine).unwrap_or(true);
    let chosen =
        live.iter().find(|anchor| choice == Some(device_choice(anchor).as_str())).or_else(|| live.first());
    let first = chosen.is_some() && chosen.map(|anchor| &anchor.id) == live.first().map(|anchor| &anchor.id);
    let moved = save.moved.as_deref().filter(|_| mine).unwrap_or_default();
    let changes = changes(live, moved);
    let notes = definition_notes(state, plate);
    let hint = match (chosen, first, notes) {
        (Some(chosen), true, Some(notes)) => Some(notes.first_moved.replace("{first}", &chosen.name)),
        _ => None,
    };
    let anchors = live
        .iter()
        .map(|anchor| {
            let choose = Command::Job(JobCmd::SaveAnchorChoice(device_choice(anchor)));
            (chosen.map(|chosen| &chosen.id) == Some(&anchor.id), action(state, anchor.name.clone(), choose))
        })
        .collect();
    let others: Vec<&str> = live.iter().skip(1).map(|anchor| anchor.name.as_str()).collect();
    let follow = (first && !others.is_empty()).then(|| ToggleVm {
        label: format!("Move {}", others.join(" and ")),
        hint: notes.map(|notes| notes.follow_hint.clone()),
        on: Some(follow),
        action: action(state, "Move Other Anchors", Command::Job(JobCmd::SaveAnchorFollow(!follow))),
    });
    let writing = state.anchors.writing;
    let request = WriteAnchorsRequest { anchors: moved.to_vec() };
    let write = action(state, "Write Anchors", Command::Machine(MachineCmd::WriteAnchors(request)));
    let mut cancel = cancel(state);
    if writing {
        cancel.availability = Availability::unavailable(WRITING);
    }
    let mut anchor = SelectFieldVm::marked("Anchor", anchors);
    anchor.hint = hint;
    SaveAsAnchorVm {
        title: "Save as an anchor?",
        anchor,
        follow,
        columns: ["Anchor", "Machine"],
        changes,
        cancel,
        save: write,
    }
}

/// What the setup's machine definition says about its anchors moving, when it says anything.
fn definition_notes<'a>(state: &'a AppState, plate: &SetupId) -> Option<&'a AnchorNotes> {
    let outline = &state.workspace.outline;
    let kit = outline.setup(plate)?.definition.as_deref()?;
    outline.definitions.iter().find(|item| item.id == kit)?.anchor_notes.as_ref()
}

/// How Save as anchor names a device anchor among its choices.
fn device_choice(anchor: &MachineAnchor) -> String {
    format!("device:{}", anchor.id)
}

/// To the micrometre, as anchors are stored.
fn micrometre(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}
