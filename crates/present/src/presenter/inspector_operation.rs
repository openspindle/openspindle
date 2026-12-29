//! The operation inspector (P18), with the Add operation, Probing and NC source dialogs. The
//! editors' rows are the outline's `params`, found by key and written out in forms' order.

use std::sync::Arc;

use openspindle_app::{
    AppState, Command, Dialog, FlowCmd, PickMode, PrepareCmd, SelectMode, ShellCmd, availability,
};
use openspindle_ports::{
    Edit, FlowSubject, ItemRef, OperationId, OperationKind, OperationOutline, OperationParam, ParamKey,
    ParamValue, ProbingTask, SectionKind, SetupId, SetupOutline, ToolpathData,
};

use super::param_words::{choice_label, param_hint, param_label};
use super::{action, close, inspector_tools, pcb, picking, shell, tool_library};
use crate::icon::IconId;
use crate::image::{ImageKey, ImageVm};
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AddOperationVm, AxesFieldVm, ChoiceActionVm, CodeListingVm, EmptyVm, FieldGroupVm, FieldKindVm,
    FieldVm, ItemRowVm, Listing, ListingHeaderVm, ListingModel, MediaVm, NcSourceVm, NumberFieldVm,
    NumberTarget, OperationInspectorVm, ParamTarget, ProbingVm, ReadingVm, SelectFieldVm, TextFieldVm,
    TileVm, ToggleVm, ToolNumberTarget,
};

const SUPPRESS_HINT: &str = "Leaves the operation out of the program.";
const STOP_BEFORE_HINT: &str = "Stops the program before this operation.";
/// What Probing and PCB do, as the Prepare toolbar's tooltips say.
pub(super) const PROBING_DESCRIPTION: &str =
    "Probe the top surface, map heights, trace the outline or find the work origin.";
pub(super) const PCB_DESCRIPTION: &str = "Create operations from Gerber and Excellon files or a KiCad board.";

/// The operation selected on the selected setup: the first of the selection, or the operation a
/// selected section belongs to.
fn selected_operation(state: &AppState) -> Option<(&SetupOutline, &OperationOutline)> {
    let plate = state.workspace.outline.selected_setup()?;
    let operation = state.prepare.selection.iter().find_map(|item| match item {
        ItemRef::Operation { setup: owner, operation } | ItemRef::Section { setup: owner, operation, .. }
            if *owner == plate.id =>
        {
            Some(operation)
        }
        _ => None,
    })?;
    let operation = plate.operations.iter().find(|item| item.id == *operation)?;
    Some((plate, operation))
}

/// The selected operation's inspector; None when no operation of the selected setup is selected.
pub(super) fn vm(state: &AppState) -> Option<OperationInspectorVm> {
    let (plate, operation) = selected_operation(state)?;
    let rows = Rows { state, plate, operation };
    let edit = |edit: Edit| Command::Edit(edit);
    let (plate_id, operation_id) = (plate.id.clone(), operation.id.clone());
    let stop_before = {
        let command = edit(Edit::OperationStopBefore {
            setup: plate_id.clone(),
            operation: operation_id.clone(),
            stop_before: !operation.stop_before,
        });
        ToggleVm {
            hint: Some(STOP_BEFORE_HINT.to_owned()),
            label: "Pause Before".to_owned(),
            on: Some(operation.stop_before),
            action: action(state, "Pause Before", command),
        }
    };
    let suppress = {
        let command = edit(Edit::SuppressOperation {
            setup: plate_id.clone(),
            operation: operation_id.clone(),
            suppressed: !operation.suppressed,
        });
        ToggleVm {
            hint: Some(SUPPRESS_HINT.to_owned()),
            label: "Suppressed".to_owned(),
            on: Some(operation.suppressed),
            action: action(state, "Suppressed", command),
        }
    };
    let name = TextFieldVm::operation_name(plate_id.clone(), operation_id.clone(), operation.name.clone());
    let mut basics = vec![
        FieldVm::new(FieldKindVm::Text(name)),
        FieldVm::new(FieldKindVm::Check(stop_before)),
        FieldVm::new(FieldKindVm::Check(suppress)),
    ];
    let mut alerts = Vec::new();
    let mut updating = None;
    let mut editor = Vec::new();
    match operation.kind {
        OperationKind::File => basics.extend(rows.switch(ParamKey::FilePark)),
        OperationKind::Pcb => {
            if let Some(parts) = pcb::inspector(state, plate, operation) {
                alerts = parts.alerts;
                updating = parts.updating;
                editor.push(FieldGroupVm::new(parts.fields));
            }
        }
        OperationKind::Probing => editor = rows.probing(),
    }
    let mut groups = vec![FieldGroupVm::new(basics)];
    groups.extend(editor);
    groups.extend(tools(state, plate, operation));
    groups.extend(feeds(operation));
    Some(OperationInspectorVm {
        title: operation.name.clone(),
        setup: plate_id,
        operation: operation_id,
        alerts,
        groups,
        updating,
    })
}

/// Why an operation's speeds and feedrates are not changed here: its Fusion operation's are.
const FEEDS_REASON: &str = "Change it in Autodesk Fusion, then use Update from Autodesk Fusion.";

/// An operation's Feed & Speed, as its Fusion operation posted it (`FusionLink::feeds`): each
/// speed and feedrate Fusion says, shown in its field and not changed here. None for an operation
/// without them.
fn feeds(operation: &OperationOutline) -> Option<FieldGroupVm> {
    let feeds = operation.fusion.as_ref()?.feeds?;
    let rows = [
        ("Spindle Speed", feeds.spindle_speed, "rpm"),
        ("Ramp Spindle Speed", feeds.ramp_spindle_speed, "rpm"),
        ("Cutting Feedrate", feeds.cutting, "mm/min"),
        ("Lead-In Feedrate", feeds.lead_in, "mm/min"),
        ("Lead-Out Feedrate", feeds.lead_out, "mm/min"),
        ("Transition Feedrate", feeds.transition, "mm/min"),
        ("Ramp Feedrate", feeds.ramp, "mm/min"),
        ("Plunge Feedrate", feeds.plunge, "mm/min"),
    ];
    let fields: Vec<FieldVm> = rows
        .into_iter()
        .filter_map(|(label, value, unit)| {
            let field = NumberFieldVm::typed(label, Some(value?))
                .with_unit(Some(unit))
                .with_decimals(Some(0))
                .with_availability(Availability::unavailable(FEEDS_REASON));
            Some(FieldVm::new(FieldKindVm::Number(field)))
        })
        .collect();
    (!fields.is_empty()).then(|| FieldGroupVm::titled("Feed & Speed", fields))
}

/// A probing task's icon, wherever a probing operation or strategy shows one.
pub(super) fn task_icon(task: ProbingTask) -> IconId {
    match task {
        ProbingTask::Grid => IconId::LandPlot,
        ProbingTask::SingleSurface => IconId::ArrowDownToLine,
        ProbingTask::Outline => IconId::SquareDashed,
        ProbingTask::Inspection => IconId::ScanSearch,
        ProbingTask::Origin => IconId::Axis3d,
    }
}

/// The operation's rows, found by key.
struct Rows<'a> {
    state: &'a AppState,
    plate: &'a SetupOutline,
    operation: &'a OperationOutline,
}

impl Rows<'_> {
    fn find(&self, key: ParamKey) -> Option<&OperationParam> {
        self.operation.params.iter().find(|row| row.key == key)
    }

    fn target(&self, row: &OperationParam) -> ParamTarget {
        ParamTarget {
            setup: self.plate.id.clone(),
            operation: self.operation.id.clone(),
            key: row.key.clone(),
            revision: self.operation.revision,
        }
    }

    /// The command and availability of sending `value` for `row` (refused with its lock, or a
    /// choice's reason).
    fn send(&self, row: &OperationParam, label: impl Into<String>, value: ParamValue) -> ActionVm {
        action(self.state, label, self.target(row).command(value))
    }

    fn number(&self, key: ParamKey) -> Option<FieldVm> {
        let row = self.find(key)?;
        let (value, integer) = match &row.value {
            ParamValue::Number(value) => (Some(*value), false),
            ParamValue::Integer(value) => (Some(*value as f64), true),
            ParamValue::Unset => (None, false),
            _ => return None,
        };
        Some(FieldVm::new(FieldKindVm::Number(self.number_field(row, value, integer))))
    }

    fn number_field(&self, row: &OperationParam, value: Option<f64>, integer: bool) -> NumberFieldVm {
        let target = self.target(row);
        let placeholder = if row.key == ParamKey::PlacementZ { "Height" } else { "" };
        let availability = availability(self.state, &target.command(row.value.clone()));
        NumberFieldVm::new(param_label(&row.key).to_owned(), value, NumberTarget::Operation(target))
            .with_key(row.key.text())
            .with_hint(param_hint(row))
            .with_axis(row.axis)
            .with_unit(row.unit.clone())
            .whole(integer)
            .optional(row.optional)
            .with_placeholder(placeholder)
            .with_availability(availability.into())
    }

    fn switch(&self, key: ParamKey) -> Option<FieldVm> {
        let row = self.find(key)?;
        let ParamValue::Bool(on) = row.value else { return None };
        let toggle = ToggleVm {
            hint: param_hint(row),
            label: param_label(&row.key).to_owned(),
            on: Some(on),
            action: self.send(row, param_label(&row.key).to_owned(), ParamValue::Bool(!on)),
        };
        Some(FieldVm::new(FieldKindVm::Check(toggle)))
    }

    fn select_vm(&self, key: ParamKey) -> Option<SelectFieldVm> {
        let row = self.find(key)?;
        // Unset: nothing chosen yet, which the select's placeholder says.
        let chosen = match &row.value {
            ParamValue::Choice(chosen) => Some(chosen),
            ParamValue::Unset => None,
            _ => return None,
        };
        let options = row
            .choices
            .iter()
            .map(|choice| self.send(row, choice_label(choice), ParamValue::Choice(choice.value.clone())))
            .collect();
        Some(SelectFieldVm {
            hint: param_hint(row),
            ..SelectFieldVm::new(
                param_label(&row.key).to_owned(),
                options,
                chosen.and_then(|chosen| row.choices.iter().position(|choice| choice.value == *chosen)),
            )
        })
    }

    fn select(&self, key: ParamKey) -> Option<FieldVm> {
        self.select_vm(key).map(|select| FieldVm::new(FieldKindVm::Select(select)))
    }

    /// The row's action as a button named by the row, explained by its hint.
    fn apply(&self, key: ParamKey, icon: IconId) -> Option<ActionVm> {
        let row = self.find(key)?;
        let button = self.send(row, param_label(&row.key).to_owned(), ParamValue::Apply).with_icon(icon);
        Some(match param_hint(row) {
            Some(hint) => button.with_tooltip(hint),
            None => button,
        })
    }

    /// A button in a row of its own, under no label.
    fn button(action: ActionVm) -> FieldVm {
        FieldVm::new(FieldKindVm::Action { label: String::new(), hint: None, action })
    }

    /// A probing operation's groups: its strategy, probe and task's settings, then where it starts.
    /// None while its machine has no method for its strategy, which its diagnostic says.
    fn probing(&self) -> Vec<FieldGroupVm> {
        let Some(mut probe) = self.select_vm(ParamKey::ProbingProbe) else { return Vec::new() };
        probe.placeholder = Some("Select Probe".to_owned());
        let Some(strategy) = self.select(ParamKey::ProbingStrategy) else { return Vec::new() };
        let mut fields = vec![strategy, FieldVm::new(FieldKindVm::Select(probe))];
        let mut placement = None;
        match self.operation.task {
            Some(ProbingTask::SingleSurface) => {
                fields.extend(
                    [
                        self.number(ParamKey::SingleSurfaceProbeTravel),
                        self.number(ParamKey::SingleSurfaceClearance),
                    ]
                    .into_iter()
                    .flatten(),
                );
                fields.extend(self.switch(ParamKey::SingleSurfaceOverrideWcs));
                placement =
                    Some(self.placement(self.apply(ParamKey::SingleSurfaceCenter, IconId::LocateFixed)));
            }
            Some(ProbingTask::Grid) => {
                fields.extend(self.apply(ParamKey::GridFit, IconId::Scan).map(Self::button));
                let keys = [
                    ParamKey::GridWidth,
                    ParamKey::GridDepth,
                    ParamKey::GridColumns,
                    ParamKey::GridRows,
                    ParamKey::GridClearance,
                ];
                fields.extend(keys.into_iter().filter_map(|key| self.number(key)));
                fields.extend(self.switch(ParamKey::GridReview));
                placement = Some(self.placement(None));
            }
            Some(ProbingTask::Outline) => {
                fields.extend(self.select(ParamKey::OutlineTarget));
                for row in
                    self.operation.params.iter().filter(|row| matches!(row.key, ParamKey::OutlineEdge(_)))
                {
                    let name = self.edge_name(row);
                    let remove =
                        self.send(row, format!("Remove {name}"), ParamValue::Apply).with_icon(IconId::X);
                    let edge = ReadingVm::new(name, "", "");
                    fields.push(FieldVm::new(FieldKindVm::Reading(edge)).with_end(remove));
                }
                if let Some(row) = self.find(ParamKey::OutlineStockOutline) {
                    fields.push(Self::button(self.pick_edges()));
                    fields.push(Self::button(self.send(
                        row,
                        param_label(&row.key).to_owned(),
                        ParamValue::Apply,
                    )));
                }
                fields.extend(
                    [self.number(ParamKey::OutlineTravelZ), self.number(ParamKey::OutlineFeed)]
                        .into_iter()
                        .flatten(),
                );
                fields.extend(self.switch(ParamKey::OutlinePause));
            }
            Some(ProbingTask::Origin) => {
                // What it probes, which says the corner too.
                let datum = self.select(ParamKey::OriginDatum);
                let corner = match datum {
                    Some(_) => self.select(ParamKey::OriginAxes),
                    None => self.select(ParamKey::OriginCorner).or_else(|| self.select(ParamKey::OriginAxes)),
                };
                fields.extend(datum);
                fields.extend(corner);
                let keys = [ParamKey::OriginDistanceX, ParamKey::OriginDistanceY, ParamKey::OriginDepth];
                fields.extend(keys.into_iter().filter_map(|key| self.number(key)));
                fields.extend(self.switch(ParamKey::OriginOverrideWcs));
                placement = Some(self.placement(None));
            }
            Some(ProbingTask::Inspection) => {
                if let Some(edge) = self.select(ParamKey::InspectionEdge) {
                    fields.push(edge.with_end(self.pick_edge()));
                }
                fields.extend(self.select(ParamKey::InspectionFeature));
                let keys = [
                    ParamKey::InspectionPoints,
                    ParamKey::InspectionSpan,
                    ParamKey::InspectionSizeX,
                    ParamKey::InspectionSizeY,
                    ParamKey::InspectionPointsPerSide,
                    ParamKey::InspectionDepth,
                    ParamKey::InspectionApproach,
                    ParamKey::InspectionOvertravel,
                    ParamKey::InspectionFeed,
                    ParamKey::InspectionProbeTravel,
                    ParamKey::InspectionClearance,
                    ParamKey::InspectionTolerance,
                ];
                fields.extend(keys.into_iter().filter_map(|key| self.number(key)));
                placement = Some(self.placement(None));
            }
            _ => {}
        }
        let mut groups = vec![FieldGroupVm::new(fields)];
        groups.extend(placement);
        groups
    }

    /// A traced edge's row's name: the edge's, else "Missing edge" for one no longer on the setup.
    fn edge_name(&self, row: &OperationParam) -> String {
        let ParamValue::Edges(edges) = &row.value else { return String::new() };
        let edge = edges.first();
        self.plate
            .edges()
            .into_iter()
            .find(|item| Some(&item.edge) == edge)
            .map_or_else(|| "Missing edge".to_owned(), |item| item.label.clone())
    }

    /// Picking the edge a straightness inspection measures in the 3D view: the edge clicked is the
    /// one.
    fn pick_edge(&self) -> ActionVm {
        let (plate, operation) = (self.plate.id.clone(), self.operation.id.clone());
        let key = ParamKey::InspectionEdge;
        picking::button(self.state, PickMode::Edges { setup: plate, operation, key }, "Pick", None)
    }

    /// Picking the edges an outline traces in the 3D view.
    fn pick_edges(&self) -> ActionVm {
        let (plate, operation) = (self.plate.id.clone(), self.operation.id.clone());
        let key = ParamKey::OutlineEdges;
        picking::button(self.state, PickMode::Edges { setup: plate, operation, key }, "Pick", None)
    }

    /// Picking where the operation starts in the 3D view: kept from an anchor, so not without
    /// the setup's device's anchors, as the app says.
    fn pick_start(&self) -> ActionVm {
        let (plate, operation) = (self.plate.id.clone(), self.operation.id.clone());
        let key = ParamKey::PlacementPick;
        let mode = PickMode::Point { setup: plate, operation, key };
        picking::button(self.state, mode, "Pick", None)
    }

    /// Its X, Y and Z, as many as the placement has.
    fn position(&self) -> Option<AxesFieldVm> {
        let fields: Vec<NumberFieldVm> = [ParamKey::PlacementX, ParamKey::PlacementY, ParamKey::PlacementZ]
            .into_iter()
            .filter_map(|key| {
                let row = self.find(key)?;
                let (value, integer) = match &row.value {
                    ParamValue::Number(value) => (Some(*value), false),
                    ParamValue::Integer(value) => (Some(*value as f64), true),
                    ParamValue::Unset => (None, false),
                    _ => return None,
                };
                Some(self.number_field(row, value, integer))
            })
            .collect();
        (!fields.is_empty()).then(|| AxesFieldVm { label: "Position".to_owned(), hint: None, fields })
    }

    /// Where it starts: Pick and the task's action at the legend's end, the reference, then X, Y
    /// and Z.
    fn placement(&self, center: Option<ActionVm>) -> FieldGroupVm {
        // Only where there is more than the probe position to choose (`references.length > 1`).
        let reference =
            self.select_vm(ParamKey::PlacementReference).filter(|select| select.options.len() > 1);
        let fields = reference
            .map(|select| FieldVm::new(FieldKindVm::Select(select)))
            .into_iter()
            .chain(self.position().map(|axes| FieldVm::new(FieldKindVm::Axes(axes))))
            .collect();
        let mut group = FieldGroupVm::titled("Placement", fields).with_action(self.pick_start());
        if let Some(center) = center {
            group = group.with_action(center);
        }
        group
    }
}

/// The operation's own tool numbers and the setup's table entries they use, a group each (an NC
/// program imported whole can name several): the tool's card and its number.
fn tools(state: &AppState, plate: &SetupOutline, operation: &OperationOutline) -> Vec<FieldGroupVm> {
    let library = &state.workspace.outline.tools;
    operation
        .tools
        .iter()
        .map(|binding| {
            let entry = plate.tools.iter().find(|entry| entry.number == binding.setup);
            let tool = entry
                .and_then(|entry| entry.tool.as_ref())
                .and_then(|id| library.iter().find(|tool| &tool.id == id));
            let assign = tool_library::assign_action(state, &plate.id, binding.setup);
            let card = inspector_tools::card(tool, "Select Tool", None, assign);
            let mut field = FieldVm::new(FieldKindVm::Tool { label: "Tool".to_owned(), card });
            if let Some(tool) = tool.filter(|tool| is_program_tool(tool)) {
                field = field.with_end(keep_tool(state, tool));
            }
            let number = binding.setup.map(|number| tool_number(state, plate, number));
            FieldGroupVm::new(std::iter::once(field).chain(number.map(FieldVm::new)).collect())
        })
        .collect()
}

/// Whether `tool` is one the program describes, kept with the project and not in the library.
fn is_program_tool(tool: &openspindle_ports::Tool) -> bool {
    tool.source.as_ref().is_some_and(|source| source.format == openspindle_ports::ToolSourceFormat::Program)
}

/// "Add to Library": the project's tools with `tool` no longer the program's, so the library
/// keeps it.
fn keep_tool(state: &AppState, tool: &openspindle_ports::Tool) -> ActionVm {
    let tools = state
        .workspace
        .outline
        .tools
        .iter()
        .map(|own| match own.id == tool.id {
            true => openspindle_ports::Tool { source: None, ..own.clone() },
            false => own.clone(),
        })
        .collect();
    let edit = Edit::LibraryTools { tools, default_tool: None };
    action(state, "Add to Library", Command::Edit(edit)).with_icon(IconId::Plus)
}

/// The table entry `number` as a field that moves it, and every operation that runs as it, to
/// another number of the setup's machine (its machine definition's tool numbers), refusing the numbers its
/// firmware keeps and those other entries hold; a reading for one its firmware keeps, and where
/// the machine has no tool numbers.
fn tool_number(state: &AppState, plate: &SetupOutline, number: i64) -> FieldKindVm {
    let outline = &state.workspace.outline;
    let numbers = plate
        .definition
        .as_ref()
        .and_then(|kit| outline.definitions.iter().find(|item| &item.id == kit))
        .map(|kit| &kit.tool_numbers);
    let reading = ReadingVm::new("Tool Number", number.to_string(), "");
    let Some(numbers) = numbers else { return FieldKindVm::Reading(reading) };
    if let Some(kept) = numbers.kept(Some(number)) {
        return FieldKindVm::Reading(reading.with_hint(format!("Reserved for the {}.", kept.name)));
    }
    let target = ToolNumberTarget { setup: plate.id.clone(), from: number };
    let held = plate.tools.iter().filter(|entry| entry.number != Some(number)).filter_map(|entry| {
        let other = entry.number?;
        let reason = match entry.name.as_deref() {
            Some(holder) => format!("T{other} is used by {holder}."),
            None => format!("T{other} is in use."),
        };
        Some((other as f64, reason))
    });
    let kept = numbers.kept.iter().map(|kept| (kept.number as f64, kept.refusal.clone()));
    let field =
        NumberFieldVm::new("Tool Number", Some(number as f64), NumberTarget::ToolNumber(target)).whole(true);
    FieldKindVm::Number(
        field
            .with_range(Some((numbers.first as f64, numbers.last as f64)))
            .with_problems(numbers.out_of_range.clone(), "Enter a tool number.")
            .with_refused(kept.chain(held).collect()),
    )
}

// ---------------------------------------------------------------------------------------------
// Add operation and Probing

pub(super) fn add_dialog(state: &AppState, plate: &SetupId) -> AddOperationVm {
    let probing = probing_dialog(state, plate);
    let open_pcb = action(state, "PCB", shell(ShellCmd::OpenDialog(Dialog::Pcb(Some(plate.clone())))));
    // The dialog keeps the Probing step itself: the row only says whether Probing can add.
    let open_probing = action(state, "Probing", shell(ShellCmd::OpenDialog(Dialog::Probing(plate.clone()))));
    AddOperationVm {
        title: "Add Operation",
        pcb: ItemRowVm::new("pcb", "PCB").with_media(MediaVm::Icon(IconId::CircuitBoard)).with_open(open_pcb),
        probing: ItemRowVm::new("probing", "Probing")
            .with_media(MediaVm::Icon(IconId::Crosshair))
            .with_choice(open_probing.availability().clone()),
        probing_step: probing,
        back: "Back",
        close: close(state),
    }
}

/// A new operation's id on the setup: `<strategy>-<n>`, the lowest `n` no operation has.
fn new_operation_id(plate: &SetupOutline, strategy: &str) -> OperationId {
    let taken = |id: &str| plate.operations.iter().any(|operation| operation.id.0 == id);
    let id =
        (1..).map(|n| format!("{strategy}-{n}")).find(|id| !taken(id)).unwrap_or_else(|| strategy.to_owned());
    OperationId::new(id)
}

pub(super) fn probing_dialog(state: &AppState, plate: &SetupId) -> ProbingVm {
    let outline = state.workspace.outline.setup(plate);
    let probing = outline.map(|outline| &outline.probing);
    let strategies = match outline {
        Some(outline) => outline
            .probing
            .strategies
            .iter()
            .map(|offer| {
                let id = new_operation_id(outline, offer.id.as_str());
                let add =
                    Edit::ProbingAdd { setup: plate.clone(), strategy: offer.id, operation: id.clone() };
                let add = action(state, "Add to Setup", Command::Edit(add));
                let start = FlowSubject::Strategy {
                    setup: plate.clone(),
                    strategy: offer.id,
                    variant: None,
                    probe: None,
                };
                let mut run = action(state, "Start Interactive", Command::Flow(FlowCmd::Start(start)));
                if let Some(reason) = &offer.run_unavailable {
                    run.availability = Availability::unavailable(reason.clone());
                }
                let fallback = task_icon(offer.task);
                let picture = match &offer.picture {
                    Some(key) => crate::image::image_vm(state, key, fallback),
                    None => ImageVm {
                        key: ImageKey(
                            format!(
                                "probing/{}/{}",
                                offer.id.as_str(),
                                offer.tool.as_deref().unwrap_or_default()
                            )
                            .into(),
                        ),
                        bytes: None,
                        fallback,
                    },
                };
                // Selectable while either button acts: an inspection a job cannot run on the
                // machine still runs interactively, touch by touch.
                let availability = match &offer.unavailable {
                    Some(reason) if !offer.interactive || offer.run_unavailable.is_some() => {
                        Availability::unavailable(reason.clone())
                    }
                    _ => Availability::allowed(),
                };
                let add = add
                    .then(Command::Prepare(PrepareCmd::Select {
                        items: vec![ItemRef::Operation { setup: plate.clone(), operation: id }],
                        mode: SelectMode::Replace,
                    }))
                    .then(shell(ShellCmd::CloseDialog));
                let run = run.then(shell(ShellCmd::CloseDialog));
                // A strategy a job cannot run (an inspection) offers only Start Interactive.
                let addable = offer.unavailable.is_none();
                let mut choice = if addable { add.clone() } else { run.clone() };
                choice.label = offer.name.clone();
                choice.availability = availability;
                let media = MediaVm::Scene {
                    picture,
                    scene: super::strategy_picture::picture(state, outline, offer),
                };
                let mut tile =
                    TileVm::new(offer.id.as_str(), media, ChoiceActionVm { selected: false, action: choice })
                        .with_hint(offer.description.clone())
                        .with_note(offer.note.clone())
                        .with_action(run);
                if addable {
                    tile = tile.with_action(add);
                }
                tile
            })
            .collect(),
        None => Vec::new(),
    };
    ProbingVm {
        title: "Probing",
        legend: "Strategy",
        unavailable: probing.and_then(|probing| probing.unavailable.clone()),
        strategies,
        close: close(state),
    }
}

// ---------------------------------------------------------------------------------------------
// NC source

/// The NC source dialog's listing: the program's line starts, found once per program, and the
/// operation's listing, made once per program and operation.
#[derive(Default)]
pub(super) struct SourceMemo {
    starts: Option<(Arc<str>, Arc<[usize]>)>,
    listing: Option<(Arc<str>, OperationId, Arc<ListingModel>)>,
}

impl SourceMemo {
    fn starts(&mut self, program: &Arc<str>) -> Arc<[usize]> {
        if let Some((known, starts)) = &self.starts
            && Arc::ptr_eq(known, program)
        {
            return Arc::clone(starts);
        }
        let mut starts = vec![0];
        starts.extend(program.match_indices('\n').map(|(at, _)| at + 1).filter(|&at| at < program.len()));
        let starts: Arc<[usize]> = starts.into();
        self.starts = Some((Arc::clone(program), Arc::clone(&starts)));
        starts
    }

    fn listing(&mut self, data: &ToolpathData, operation: &OperationOutline) -> Option<Arc<ListingModel>> {
        if let Some((known, id, model)) = &self.listing
            && Arc::ptr_eq(known, &data.program)
            && *id == operation.id
        {
            return Some(Arc::clone(model));
        }
        let index = data.operations.iter().position(|span| span.id == operation.id)?;
        let span = &data.operations[index];
        let starts = self.starts(&data.program);
        let first = usize::try_from(span.first_line).ok()?.checked_sub(1)?;
        let last = usize::try_from(span.last_line).ok()?.checked_sub(1)?;
        let lines = Listing::part(&data.program, &starts, first, last)?;
        // A section that began before the operation's first line is headed there.
        let headers = data
            .sections
            .iter()
            .filter(|section| usize::from(section.operation) == index)
            .map(|section| ListingHeaderVm {
                code: false,
                line: section.first_line.clamp(span.first_line, span.last_line),
                label: section.name.clone(),
                icon: section_icon(section.kind),
            })
            .collect();
        let model = ListingModel::starting_at(span.first_line, lines, None, headers, Default::default());
        let model = Arc::new(model);
        self.listing = Some((Arc::clone(&data.program), operation.id.clone(), Arc::clone(&model)));
        Some(model)
    }
}

/// A section header's icon in the operation's listing.
fn section_icon(kind: SectionKind) -> IconId {
    match kind {
        SectionKind::Setup => IconId::Settings2,
        SectionKind::ToolChange => IconId::Wrench,
        SectionKind::Probe => IconId::LandPlot,
        SectionKind::SingleSurface => IconId::ArrowDownToLine,
        SectionKind::Scan => IconId::SquareDashed,
        SectionKind::Message => IconId::MessageSquare,
        SectionKind::Pause => IconId::Pause,
        _ => IconId::Route,
    }
}

pub(super) fn nc_source_dialog(
    state: &AppState,
    plate: &SetupId,
    operation: &OperationId,
    memo: &mut SourceMemo,
) -> NcSourceVm {
    let outline = state.workspace.outline.setup(plate);
    let found = outline.and_then(|outline| outline.operations.iter().find(|item| item.id == *operation));
    let data = state.toolpaths.get(plate).and_then(|slot| slot.ready());
    let model = match (data, found) {
        (Some(data), Some(found)) => memo.listing(data, found),
        _ => None,
    };
    NcSourceVm {
        title: found.map_or_else(|| "NC Program".to_owned(), |found| found.name.clone()),
        empty: model.is_none().then(|| EmptyVm::new("No program")),
        listing: model.map(|model| CodeListingVm {
            model,
            line: None,
            marks: Arc::default(),
            seek: None,
            follow: false,
            start: None,
            start_from: None,
        }),
        close: close(state),
    }
}
