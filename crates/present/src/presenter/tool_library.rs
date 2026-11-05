//! The tool library dialog: the list of library and catalog tools with its filters, the
//! tool editor and its tabs, and choosing a tool.

use std::sync::Arc;

use openspindle_app::{AppState, Command, ToolColumn, ToolScope, ToolTab, ToolsCmd, ToolsPendingChoice};
use openspindle_ports::tools::ProbeTouch;
use openspindle_ports::{CuttingPreset, Handedness, SetupId, Tool, ToolHolder, ToolSegment};

use super::action;
use super::tool_list::{ListMemo, status_text};
use crate::IconId;
use crate::tool_shape::{kind_key, tool_shape};
use crate::vm::Availability;
use crate::vm::{
    ActionVm, AlertVariantVm, AlertVm, ColumnWidth, CuttingPresetsVm, EmptyLook, EmptyVm, FieldGroupVm,
    FieldKindVm, FieldValue, FieldVm, GeometryField, HeaderVm, HolderField, ItemRowVm, LoadingVm,
    NumberFieldVm, NumberTarget, PostField, PresetField, ReadingVm, SegmentField, SegmentPart, SelectFieldVm,
    Severity, SortDirection, StatusLineVm, TableColumnVm, TextFieldVm, TextTarget, ToggleGroupVm, ToggleVm,
    ToolEditorVm, ToolField, ToolLibraryVm, ToolPictureVm, ToolRowsVm, ToolTabVm, ToolTarget, ToolUnit,
};

const TOUCHES_HINT: &str = "Z Only touches along Z; X, Y and Z is a 3D touch probe.";
/// The tool materials Fusion names in its libraries, as it writes them.
const MATERIALS: &[(&str, &str)] = &[("carbide", "Carbide"), ("hss", "HSS")];
const LOADING: &str = "Loading catalogs…";

fn tools(cmd: ToolsCmd) -> Command {
    Command::Tools(cmd)
}

/// `label` emitting `cmd`, refused for `blocked` where the app allows it.
fn control(state: &AppState, label: &str, cmd: ToolsCmd, blocked: Option<&str>) -> ActionVm {
    let mut vm = action(state, label, tools(cmd));
    if let Some(reason) = blocked
        && vm.availability.allowed
    {
        vm.availability = Availability::unavailable(reason);
    }
    vm
}

/// An option of a select, marked whether it is the one chosen.
fn choice(state: &AppState, label: &str, cmd: ToolsCmd, selected: bool) -> (bool, ActionVm) {
    (selected, action(state, label, tools(cmd)))
}

pub(super) fn dialog(state: &AppState, memo: &mut ListMemo) -> ToolLibraryVm {
    let view = &state.tools;
    let list = memo.list(state);
    let dialog = &view.dialog;
    let outline = &state.workspace.outline;
    let loading = view.catalogs_loading;
    let editing_id = view.editing_id();
    let saved = editing_id.as_deref().and_then(|id| view.entry(id));
    // A tool saved a moment ago is in the library before the list's merge catches up.
    let stored =
        || editing_id.as_deref().and_then(|id| outline.tools.iter().find(|tool| tool.id == id)).cloned();
    let editing: Option<Tool> =
        dialog.draft.clone().or_else(|| saved.map(|entry| entry.tool.clone())).or_else(stored);
    let dirty = dialog.draft.is_some();
    let catalog = match dirty {
        true => None,
        false => saved.and_then(|entry| entry.catalog.as_deref()),
    };
    let pending = dialog.pending.is_some();
    let in_use = match (&dialog.assign, dialog.load) {
        (Some((plate, number)), _) => assigned(state, plate, *number),
        (None, true) => state.device.tool_pick.as_ref().map(|(_, id)| id.clone()),
        (None, false) => outline.default_tool.clone(),
    };

    let all = dialog.scope == ToolScope::All;
    let mut catalogs = vec![choice(state, "All Catalogs", ToolsCmd::Catalog(ToolScope::All), all)];
    catalogs.extend(view.catalogs.iter().map(|entry| {
        let scope = ToolScope::Catalog(entry.id.clone());
        let selected = dialog.scope == scope;
        choice(state, &entry.name, ToolsCmd::Catalog(scope), selected)
    }));
    let mine = dialog.scope == ToolScope::Mine;
    catalogs.push(choice(state, "Library", ToolsCmd::Catalog(ToolScope::Mine), mine));

    let mut kinds = vec![choice(state, "All Types", ToolsCmd::Kind(None), dialog.kind.is_none())];
    kinds.extend(list.kinds.iter().map(|kind| {
        let label = crate::vm::kind_label(kind);
        let selected = dialog.kind.as_deref() == Some(kind.as_str());
        choice(state, &label, ToolsCmd::Kind(Some(kind.clone())), selected)
    }));
    let mut shanks = vec![choice(state, "All Shanks", ToolsCmd::Shank(None), dialog.shank.is_none())];
    shanks.extend(list.shanks.iter().map(|shank| {
        let label = shank_label(shank);
        let selected = dialog.shank.as_deref() == Some(shank.as_str());
        choice(state, &label, ToolsCmd::Shank(Some(shank.clone())), selected)
    }));

    let (sorted_by, descending) = dialog.sort;
    let column = |label: &'static str, column: ToolColumn| {
        let sorted = (sorted_by == column).then_some(match descending {
            true => SortDirection::Descending,
            false => SortDirection::Ascending,
        });
        let sort = ToolsCmd::Sort { column, descending: sorted == Some(SortDirection::Ascending) };
        TableColumnVm::new(label).sortable(action(state, label, tools(sort)), sorted)
    };
    let measurement = |label: &'static str, tool_column: ToolColumn| {
        column(label, tool_column).with_width(ColumnWidth::Fit).at_end()
    };

    let status = dialog.status.as_ref().map(|status| StatusLineVm::new(Severity::Info, status_text(status)));
    let pending_name = editing.as_ref().map(|tool| tool.name.as_str()).filter(|name| !name.is_empty());
    // Where the app allows a save, one with nothing changed does nothing.
    let save_blocked = (!dirty).then_some("Nothing to save.");

    ToolLibraryVm {
        header: HeaderVm::new("Tool Library"),
        close: action(state, crate::vm::CLOSE, tools(ToolsCmd::Close)).with_icon(IconId::X),
        new_tool: action(state, "New Tool", tools(ToolsCmd::New)).with_icon(IconId::Plus),
        import: action(state, "Import File", tools(ToolsCmd::Import(None)))
            .with_icon(IconId::ArrowDownToLine),
        export: action(state, "Export", tools(ToolsCmd::Export(None))).with_icon(IconId::ArrowUpFromLine),
        catalogs: SelectFieldVm::marked("Catalog", catalogs).with_placeholder("Select Catalog"),
        catalogs_loading: loading.then(|| LoadingVm::new(LOADING)),
        catalogs_error: view.catalogs_error.as_ref().map(|error| AlertVm {
            variant: AlertVariantVm::Destructive,
            icon: None,
            title: None,
            description: Some(error.clone()),
            action: Some(action(state, "Retry", tools(ToolsCmd::RetryCatalogs))),
            ..AlertVm::default()
        }),
        pending: pending.then(|| AlertVm {
            description: Some(format!("Save changes to {}?", pending_name.unwrap_or("this tool"))),
            actions: vec![
                action(state, "Save", tools(ToolsCmd::Pending(ToolsPendingChoice::Save))),
                action(state, "Discard", tools(ToolsCmd::Pending(ToolsPendingChoice::Discard))),
                action(state, "Cancel", tools(ToolsCmd::Pending(ToolsPendingChoice::Cancel))),
            ],
            ..AlertVm::default()
        }),
        search: TextFieldVm::search("Search Tools", dialog.search.clone(), TextTarget::ToolSearch)
            .with_placeholder("Name, vendor or ID")
            .locked(dialog.busy.as_ref().map(super::reason_words::reason_text)),
        kinds: SelectFieldVm::marked("Filter Tool Type", kinds),
        shanks: SelectFieldVm::marked("Filter Shank Diameter", shanks),
        columns: vec![
            TableColumnVm::new("").with_width(ColumnWidth::Fit),
            column("Tool", ToolColumn::Name),
            measurement("Ø mm", ToolColumn::Diameter),
            measurement("Shank mm", ToolColumn::Shank),
            measurement("Flutes", ToolColumn::Flutes),
        ],
        rows: ToolRowsVm {
            entries: view.entries.clone(),
            shown: list.shown.clone(),
            editing: editing_id.clone(),
            in_use,
            // Choosing a row is refused as choosing any is (while a library file is read or written).
            choose: super::availability(state, &tools(ToolsCmd::Select(String::new()))).into(),
            busy: super::availability(state, &tools(ToolsCmd::Duplicate)).into(),
            dirty,
            library_len: outline.tools.len(),
        },
        empty: match (list.shown.is_empty(), view.entries.is_empty()) {
            (false, _) => None,
            (true, true) => Some(EmptyVm::new("No tools in this library")),
            (true, false) => Some(EmptyVm::new("No matching tools")),
        },
        undo_delete: dialog.deleted.map(|_| action(state, "Undo Delete", tools(ToolsCmd::UndoDelete))),
        editor: editing.map(|tool| editor(state, tool, catalog, &list.kinds)),
        empty_editor: EmptyVm::new("Select or create a tool"),
        errors: (!dialog.errors.is_empty()).then(|| AlertVm {
            variant: AlertVariantVm::Destructive,
            bullets: dialog.errors.iter().take(5).map(super::reason_words::reason_text).collect(),
            ..AlertVm::default()
        }),
        import_notes: dialog.import_notes.iter().take(30).cloned().collect(),
        notes_label: format!("{} import notes", dialog.import_notes.len()),
        status,
        busy: dialog.busy.as_ref().map(|busy| LoadingVm::new(super::reason_words::reason_text(busy))),
        save: control(state, "Save Changes", ToolsCmd::Save, save_blocked),
        use_tool: (dialog.assign.is_some() || dialog.load)
            .then(|| action(state, if dialog.load { "Load Tool" } else { "Use Tool" }, tools(ToolsCmd::Use))),
    }
}

/// The library tool a setup's number holds.
fn assigned(state: &AppState, plate: &SetupId, number: Option<i64>) -> Option<String> {
    let plate = state.workspace.outline.setup(plate)?;
    plate.tools.iter().find(|entry| entry.number == number)?.tool.clone()
}

/// "6 mm".
fn shank_label(key: &str) -> String {
    format!("{key} mm")
}

// ---------------------------------------------------------------------------------------------
// The editor

fn editor(state: &AppState, tool: Tool, catalog: Option<&str>, kinds: &[String]) -> ToolEditorVm {
    let view = &state.tools;
    let tab = view.dialog.tab;
    // Unavailable while a library file is read or written, or the catalogs load.
    let editable = super::availability(state, &tools(ToolsCmd::Duplicate));
    let tab_choice =
        |label: &str, value: ToolTab| (tab == value, action(state, label, tools(ToolsCmd::Tab(value))));
    let draft = Arc::new(tool);
    let content = match tab {
        ToolTab::General => ToolTabVm::Groups(vec![general(state, &draft, kinds)]),
        ToolTab::Geometry => ToolTabVm::Groups(vec![geometry(state, &draft)]),
        ToolTab::Shaft => ToolTabVm::Groups(vec![segments(state, &draft, SegmentPart::Shaft)]),
        ToolTab::Presets => ToolTabVm::Presets(Box::new(presets(state, &draft))),
        ToolTab::Holder => holder(state, &draft),
        ToolTab::PostProcessor => ToolTabVm::Groups(vec![post_processor(state, &draft)]),
    };
    // A catalog's tool shows the values it holds.
    let content = match catalog {
        Some(_) => shown(content),
        None => content,
    };
    let title = match draft.name.is_empty() {
        true => "Name of Tool".to_owned(),
        false => draft.name.clone(),
    };
    ToolEditorVm {
        title,
        tabs: ToggleGroupVm::marked(vec![
            tab_choice("General", ToolTab::General),
            tab_choice("Geometry", ToolTab::Geometry),
            tab_choice("Shaft", ToolTab::Shaft),
            tab_choice("Cutting Presets", ToolTab::Presets),
            tab_choice("Holder", ToolTab::Holder),
            tab_choice("Post Processor", ToolTab::PostProcessor),
        ]),
        tab,
        editable: editable.into(),
        content,
        picture: tool_shape(&draft).map(ToolPictureVm::from),
    }
}

// ---------------------------------------------------------------------------------------------
// A catalog's tool

/// `content` as a catalog's tool shows it: no Add, Remove, Duplicate or Delete, and each field
/// that holds a value as a reading of it.
fn shown(content: ToolTabVm) -> ToolTabVm {
    match content {
        ToolTabVm::Groups(groups) => ToolTabVm::Groups(groups.into_iter().map(read_only).collect()),
        ToolTabVm::Presets(presets) => {
            let CuttingPresetsVm { heading, rows, fields, .. } = *presets;
            ToolTabVm::Presets(Box::new(CuttingPresetsVm {
                heading: read_only(heading),
                empty: None,
                rows: rows
                    .into_iter()
                    .map(|row| ItemRowVm { actions: Vec::new(), menu: Vec::new(), ..row })
                    .collect(),
                fields: fields.into_iter().map(read_only).collect(),
            }))
        }
        ToolTabVm::Empty(_) => ToolTabVm::Groups(Vec::new()),
    }
}

/// `group` without its actions, its fields as readings of their values; the ones with none are
/// left out.
fn read_only(group: FieldGroupVm) -> FieldGroupVm {
    let fields = group.fields.into_iter().filter_map(reading).collect();
    FieldGroupVm { actions: Vec::new(), fields, ..group }
}

/// `field` as a reading of its value, with its unit; None while it holds none.
fn reading(field: FieldVm) -> Option<FieldVm> {
    let (label, hint) = (field.label().to_owned(), field.hint().map(str::to_owned));
    let mut reading = match &field.kind {
        FieldKindVm::Text(text) | FieldKindVm::TextArea { field: text, .. } => {
            ReadingVm::text(label, Some(text.value.clone()).filter(|value| !value.is_empty())?)
        }
        FieldKindVm::Number(number) => {
            number.value?;
            ReadingVm::new(label, number.text(), number.unit.clone().unwrap_or_default())
        }
        FieldKindVm::Select(select) => ReadingVm::text(label, select.chosen()?.label().to_owned()),
        FieldKindVm::Check(toggle) => {
            let value = match toggle.on.unwrap_or(false) {
                true => "Yes",
                false => "No",
            };
            ReadingVm::text(label, value)
        }
        _ => return None,
    };
    reading.hint = hint;
    Some(FieldVm::new(FieldKindVm::Reading(reading)))
}

// ---------------------------------------------------------------------------------------------
// Fields

fn text(draft: &Arc<Tool>, label: &str, field: ToolField, value: Option<&str>) -> FieldVm {
    let target = TextTarget::Tool(ToolTarget { field, draft: draft.clone() });
    let mut vm = TextFieldVm::new(label, value.unwrap_or(""), target);
    if field.clearable() {
        vm = vm.clearable();
    }
    FieldVm::new(FieldKindVm::Text(vm))
}

/// `field` as several lines.
fn text_area(field: FieldVm) -> FieldVm {
    match field.kind {
        FieldKindVm::Text(text) => {
            FieldVm { kind: FieldKindVm::TextArea { field: text, code: false }, ..field }
        }
        _ => field,
    }
}

/// A non-negative number field (empty while unknown): lengths and angles show and round to three
/// decimals, other units show what is given.
fn number(draft: &Arc<Tool>, label: &str, field: ToolField, value: Option<f64>, unit: ToolUnit) -> FieldVm {
    let vm =
        tool_number(draft, label, field, value).with_unit(Some(unit.label())).with_decimals(unit.decimals());
    FieldVm::new(FieldKindVm::Number(vm))
}

fn integer(draft: &Arc<Tool>, label: &str, field: ToolField, value: Option<i64>) -> FieldVm {
    let vm = tool_number(draft, label, field, value.map(|n| n as f64)).whole(true);
    FieldVm::new(FieldKindVm::Number(vm))
}

/// The number field of `field`, non-negative and clearable, committing the draft with it.
fn tool_number(draft: &Arc<Tool>, label: &str, field: ToolField, value: Option<f64>) -> NumberFieldVm {
    let target = NumberTarget::Tool(ToolTarget { field, draft: draft.clone() });
    NumberFieldVm::new(label, value.filter(|v| v.is_finite()), target)
        .with_range(Some((0.0, f64::MAX)))
        .optional(true)
}

/// A select over `labels`, choosing the one at `selected` as `apply` sets the draft to it.
fn pick(
    state: &AppState,
    draft: &Arc<Tool>,
    label: &str,
    labels: &[String],
    selected: Option<usize>,
    apply: impl Fn(&mut Tool, usize),
) -> FieldVm {
    let choices = labels
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let mut tool = (**draft).clone();
            apply(&mut tool, index);
            action(state, option.as_str(), tools(ToolsCmd::Draft(Box::new(tool))))
        })
        .collect();
    let placeholder = format!("Select {label}");
    let select = SelectFieldVm::new(label, choices, selected).with_placeholder(placeholder);
    FieldVm::new(FieldKindVm::Select(select))
}

/// A select over fixed `options`, set through the field's own choices.
fn pick_fixed(
    state: &AppState,
    draft: &Arc<Tool>,
    label: &str,
    field: ToolField,
    options: &[&str],
    selected: Option<usize>,
) -> FieldVm {
    let labels: Vec<String> = options.iter().map(|option| (*option).to_owned()).collect();
    pick(state, draft, label, &labels, selected, |tool, index| field.set_choice(tool, index))
}

/// A flag: a checkbox flipping `field`.
fn flag(state: &AppState, draft: &Arc<Tool>, label: &str, field: ToolField, value: Option<bool>) -> FieldVm {
    let on = value.unwrap_or(false);
    let mut tool = (**draft).clone();
    field.set_flag(&mut tool, !on);
    let toggle = ToggleVm {
        label: label.to_owned(),
        on: Some(on),
        action: action(state, label, tools(ToolsCmd::Draft(Box::new(tool)))),
        hint: None,
    };
    FieldVm::new(FieldKindVm::Check(toggle))
}

/// `field` showing `placeholder` while it is empty.
fn with_placeholder(field: FieldVm, placeholder: &str) -> FieldVm {
    match field.kind {
        FieldKindVm::Text(text) => {
            FieldVm { kind: FieldKindVm::Text(text.with_placeholder(placeholder)), ..field }
        }
        _ => field,
    }
}

/// The select `field`, its label explained by `hint`.
fn hinted(field: FieldVm, hint: &str) -> FieldVm {
    match field.kind {
        FieldKindVm::Select(select) => FieldVm {
            kind: FieldKindVm::Select(SelectFieldVm { hint: Some(hint.to_owned()), ..select }),
            ..field
        },
        _ => field,
    }
}

/// The tool types of the library, and the draft's own, as (key, label).
fn kind_options(kinds: &[String], current: &str) -> Vec<(String, String)> {
    let mut keys: Vec<String> = kinds.to_vec();
    let own = kind_key(current);
    if !own.is_empty() && !keys.contains(&own) {
        keys.push(own);
        keys.sort();
    }
    keys.into_iter().map(|key| (crate::vm::kind_label(&key), key)).collect()
}

/// The tool materials of the library, and the draft's own, as (key, label).
fn material_options(state: &AppState, current: Option<&str>) -> Vec<(String, String)> {
    let mut keys: Vec<String> = state
        .tools
        .entries
        .iter()
        .filter_map(|entry| entry.tool.material.clone())
        .chain(current.map(str::to_owned))
        .filter(|material| !material.is_empty())
        .collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .map(|key| {
            let label = match MATERIALS.iter().find(|(known, _)| *known == key) {
                Some((_, label)) => (*label).to_owned(),
                None => crate::vm::kind_label(&key),
            };
            (label, key)
        })
        .collect()
}

fn general(state: &AppState, draft: &Arc<Tool>, kinds: &[String]) -> FieldGroupVm {
    let tool = &**draft;
    let probe = tool.probe.as_ref();
    let kinds = kind_options(kinds, tool.kind.name());
    let kind_labels: Vec<String> = kinds.iter().map(|(label, _)| label.clone()).collect();
    let kind_selected = kinds.iter().position(|(_, key)| *key == kind_key(tool.kind.name()));
    let materials = material_options(state, tool.material.as_deref());
    let material_labels: Vec<String> = materials.iter().map(|(label, _)| label.clone()).collect();
    let material_selected =
        materials.iter().position(|(_, key)| Some(key.as_str()) == tool.material.as_deref());
    let mut fields = vec![
        with_placeholder(text(draft, "Name", ToolField::Name, Some(&tool.name)), "Name of Tool"),
        pick(state, draft, "Tool Type", &kind_labels, kind_selected, |tool, index| {
            if let Some((_, key)) = kinds.get(index) {
                ToolField::Kind.set(tool, FieldValue::Text(key));
            }
        }),
    ];
    if let Some(probe) = probe {
        let selected = match probe.touch {
            ProbeTouch::Z => 0,
            ProbeTouch::Xyz => 1,
        };
        let touches = pick_fixed(
            state,
            draft,
            "Touches",
            ToolField::Touches,
            &["Z Only", "X, Y and Z"],
            Some(selected),
        );
        fields.push(hinted(touches, TOUCHES_HINT));
        fields.push(flag(state, draft, "Laser Pointer", ToolField::Pointer, Some(probe.pointer)));
    }
    fields.push(pick(state, draft, "Tool Material", &material_labels, material_selected, |tool, index| {
        if let Some((_, key)) = materials.get(index) {
            tool.material = Some(key.clone());
        }
    }));
    fields.extend([
        text(draft, "Grade", ToolField::Grade, tool.grade.as_deref()),
        text(draft, "Coating", ToolField::Coating, tool.coating.as_deref()),
        text(draft, "Vendor", ToolField::Vendor, tool.vendor.as_deref()),
        text(draft, "Product ID", ToolField::ProductId, tool.product_id.as_deref()),
        text(draft, "Product URL", ToolField::ProductLink, tool.product_link.as_deref()),
        text(draft, "Vendor Description", ToolField::VendorDescription, tool.vendor_description.as_deref()),
        text_area(text(draft, "Notes", ToolField::Notes, tool.notes.as_deref())),
    ]);
    FieldGroupVm::new(fields)
}

fn geometry(state: &AppState, draft: &Arc<Tool>) -> FieldGroupVm {
    let tool = &**draft;
    let g = &tool.geometry;
    let mm = |label: &str, field: GeometryField, value: Option<f64>| {
        number(draft, label, ToolField::Geometry(field), value, ToolUnit::Millimeters)
    };
    let degrees = |label: &str, field: GeometryField, value: Option<f64>| {
        number(draft, label, ToolField::Geometry(field), value, ToolUnit::Degrees)
    };
    let geometry_text = |label: &str, field: GeometryField, value: Option<&str>| {
        text(draft, label, ToolField::Geometry(field), value)
    };
    let handedness = g.handedness.map(|hand| match hand {
        Handedness::Right => 0,
        Handedness::Left => 1,
    });
    FieldGroupVm::new(vec![
        number(draft, "Cutting Diameter", ToolField::Diameter, tool.diameter, ToolUnit::Millimeters),
        mm("Maximum Diameter", GeometryField::MaxDiameter, g.max_diameter),
        mm("Shank Diameter", GeometryField::ShankDiameter, g.shank_diameter),
        mm("Flute Length", GeometryField::FluteLength, g.flute_length),
        mm("Overall Length", GeometryField::OverallLength, g.overall_length),
        mm("Body Length", GeometryField::BodyLength, g.body_length),
        mm("Shoulder Length", GeometryField::ShoulderLength, g.shoulder_length),
        mm("Shoulder Diameter", GeometryField::ShoulderDiameter, g.shoulder_diameter),
        mm("Assembly Gauge Length", GeometryField::AssemblyGaugeLength, g.assembly_gauge_length),
        integer(draft, "Flutes", ToolField::Flutes, tool.flutes),
        pick_fixed(
            state,
            draft,
            "Handedness",
            ToolField::Geometry(GeometryField::Handedness),
            &["Right Hand", "Left Hand"],
            handedness,
        ),
        flag(
            state,
            draft,
            "Through-tool Coolant",
            ToolField::Geometry(GeometryField::CoolantThrough),
            g.coolant_through,
        ),
        mm("Corner Radius", GeometryField::CornerRadius, g.corner_radius),
        mm("Upper Radius", GeometryField::UpperRadius, g.upper_radius),
        mm("Tip Diameter", GeometryField::TipDiameter, g.tip_diameter),
        mm("Tip Length", GeometryField::TipLength, g.tip_length),
        degrees("Point Angle", GeometryField::PointAngle, g.point_angle),
        degrees("Taper Angle", GeometryField::TaperAngle, g.taper_angle),
        geometry_text("Tapered Tip", GeometryField::TaperedTip, g.tapered_tip.as_deref()),
        integer(draft, "Teeth", ToolField::Geometry(GeometryField::Teeth), g.number_of_teeth),
        mm("Minimum Thread Pitch", GeometryField::ThreadPitchMin, g.thread_pitch_min),
        mm("Maximum Thread Pitch", GeometryField::ThreadPitchMax, g.thread_pitch_max),
        degrees("Thread Profile Angle", GeometryField::ThreadProfileAngle, g.thread_profile_angle),
        geometry_text("Thread Tip", GeometryField::ThreadTip, g.thread_tip.as_deref()),
    ])
}

/// The editor's values changed by `change`, as the command that sets them.
fn draft_with(draft: &Tool, change: impl FnOnce(&mut Tool)) -> ToolsCmd {
    let mut tool = draft.clone();
    change(&mut tool);
    ToolsCmd::Draft(Box::new(tool))
}

/// The segments of `part` in `tool`: the shaft's, or the holder's when it has one.
fn segments_of(tool: &mut Tool, part: SegmentPart) -> Option<&mut Vec<ToolSegment>> {
    match part {
        SegmentPart::Shaft => Some(&mut tool.shaft.segments),
        SegmentPart::Holder => tool.holder.as_mut().map(|holder| &mut holder.segments),
    }
}

/// The segments of `part` under their legend with Add at its end: each one's three fields, the
/// first with the button that removes it.
fn segments(state: &AppState, draft: &Arc<Tool>, part: SegmentPart) -> FieldGroupVm {
    let list: &[ToolSegment] = match part {
        SegmentPart::Shaft => &draft.shaft.segments,
        SegmentPart::Holder => draft.holder.as_ref().map_or(&[], |holder| holder.segments.as_slice()),
    };
    let add = draft_with(draft, |tool| {
        if let Some(segments) = segments_of(tool, part) {
            segments.push(ToolSegment::default());
        }
    });
    let legend = match part {
        SegmentPart::Shaft => "Shaft Segments",
        SegmentPart::Holder => "Holder Segments",
    };
    let fields = list
        .iter()
        .enumerate()
        .flat_map(|(index, segment)| segment_fields(state, draft, part, index, segment))
        .collect();
    let add = action(state, "Add Segment", tools(add)).with_icon(IconId::Plus);
    FieldGroupVm::titled(legend, fields).with_action(add)
}

fn segment_fields(
    state: &AppState,
    draft: &Arc<Tool>,
    part: SegmentPart,
    index: usize,
    segment: &ToolSegment,
) -> [FieldVm; 3] {
    let n = index + 1;
    let field = |f| ToolField::Segment(part, index, f);
    let remove = draft_with(draft, |tool| {
        if let Some(segments) = segments_of(tool, part)
            && index < segments.len()
        {
            segments.remove(index);
        }
    });
    let label = match part {
        SegmentPart::Shaft => format!("Remove Shaft Segment {n}"),
        SegmentPart::Holder => format!("Remove Holder Segment {n}"),
    };
    let remove = action(state, label, tools(remove)).with_icon(IconId::X);
    let millimeters = |label: String, f, value| number(draft, &label, field(f), value, ToolUnit::Millimeters);
    [
        millimeters(format!("Height {n}"), SegmentField::Height, segment.height).with_end(remove),
        millimeters(format!("Upper Ø {n}"), SegmentField::Upper, segment.upper_diameter),
        millimeters(format!("Lower Ø {n}"), SegmentField::Lower, segment.lower_diameter),
    ]
}

/// `preferred`, or the first of `preferred-2`, `preferred-3`, … no preset of `existing` has.
fn preset_id(preferred: &str, existing: &[CuttingPreset]) -> String {
    let taken = |id: &str| existing.iter().any(|preset| preset.id == id);
    let mut id = preferred.to_owned();
    let mut suffix = 2;
    while taken(&id) {
        id = format!("{preferred}-{suffix}");
        suffix += 1;
    }
    id
}

fn presets(state: &AppState, draft: &Arc<Tool>) -> CuttingPresetsVm {
    let list = &draft.presets;
    let add = draft_with(draft, |tool| {
        let id = preset_id("preset", &tool.presets);
        tool.presets.push(CuttingPreset { id, ..CuttingPreset::default() });
    });
    let add = action(state, "Add Preset", tools(add)).with_icon(IconId::Plus);
    let row = |index: usize, preset: &CuttingPreset| {
        let copy = draft_with(draft, |tool| {
            if let Some(preset) = tool.presets.get(index).cloned() {
                let id = preset_id(&preset.id, &tool.presets);
                tool.presets.push(CuttingPreset { id, ..preset });
            }
        });
        let remove = draft_with(draft, |tool| {
            if index < tool.presets.len() {
                tool.presets.remove(index);
            }
        });
        let title = match preset.name.is_empty() {
            true => "Name of Preset",
            false => preset.name.as_str(),
        };
        ItemRowVm::new(format!("preset-{}", preset.id), title)
            .with_action(action(state, "Duplicate", tools(copy)).with_icon(IconId::Copy))
            .with_action(action(state, "Delete", tools(remove)).with_icon(IconId::Trash2))
    };
    CuttingPresetsVm {
        heading: FieldGroupVm::titled("Cutting Presets", Vec::new()).with_action(add),
        empty: list.is_empty().then(|| EmptyVm::new("No cutting presets").with_look(EmptyLook::Inline)),
        rows: list.iter().enumerate().map(|(index, preset)| row(index, preset)).collect(),
        fields: list
            .iter()
            .enumerate()
            .map(|(index, preset)| preset_fields(state, draft, index, preset))
            .collect(),
    }
}

fn preset_fields(state: &AppState, draft: &Arc<Tool>, index: usize, p: &CuttingPreset) -> FieldGroupVm {
    let field = |f| ToolField::Preset(index, f);
    let num = |label: &str, f, value, unit| number(draft, label, field(f), value, unit);
    let words = |label: &str, f, value: Option<&str>| text(draft, label, field(f), value);
    let check = |label: &str, f, value| flag(state, draft, label, field(f), value);
    use ToolUnit::{
        Degrees, MetersPerMinute, Millimeters, MillimetersPerMinute, MillimetersPerRevolution,
        MillimetersPerTooth, Rpm,
    };
    FieldGroupVm::new(vec![
        with_placeholder(words("Name", PresetField::Name, Some(&p.name)), "Name of Preset"),
        words("Material", PresetField::Material, p.material.as_deref()),
        words("Description", PresetField::Description, p.description.as_deref()),
        num("Spindle Speed", PresetField::Rpm, p.rpm, Rpm),
        num("Ramp Spindle Speed", PresetField::RampRpm, p.ramp_rpm, Rpm),
        num("Cutting Speed", PresetField::CuttingSpeed, p.cutting_speed, MetersPerMinute),
        num("Ramp Angle", PresetField::RampAngle, p.ramp_angle, Degrees),
        num("Cutting Feed", PresetField::FeedRate, p.feed_rate, MillimetersPerMinute),
        num("Plunge Feed", PresetField::PlungeFeed, p.plunge_feed, MillimetersPerMinute),
        num("Ramp Feed", PresetField::RampFeed, p.ramp_feed, MillimetersPerMinute),
        num("Lead-in Feed", PresetField::LeadInFeed, p.lead_in_feed, MillimetersPerMinute),
        num("Lead-out Feed", PresetField::LeadOutFeed, p.lead_out_feed, MillimetersPerMinute),
        num("Transition Feed", PresetField::TransitionFeed, p.transition_feed, MillimetersPerMinute),
        num("Retract Feed", PresetField::RetractFeed, p.retract_feed, MillimetersPerMinute),
        num("Feed per Tooth", PresetField::FeedPerTooth, p.feed_per_tooth, MillimetersPerTooth),
        num(
            "Feed per Revolution",
            PresetField::FeedPerRevolution,
            p.feed_per_revolution,
            MillimetersPerRevolution,
        ),
        check("Use Feed per Revolution", PresetField::UseFeedPerRevolution, p.use_feed_per_revolution),
        words("Coolant", PresetField::Coolant, p.coolant.as_deref()),
        num("Stepover", PresetField::Stepover, p.stepover, Millimeters),
        check("Use Stepover", PresetField::UseStepover, p.use_stepover),
        num("Stepdown", PresetField::Stepdown, p.stepdown, Millimeters),
        check("Use Stepdown", PresetField::UseStepdown, p.use_stepdown),
    ])
}

fn holder(state: &AppState, draft: &Arc<Tool>) -> ToolTabVm {
    let Some(holder) = draft.holder.as_ref() else {
        let add = draft_with(draft, |tool| tool.holder = Some(ToolHolder::default()));
        let add = action(state, "Add Holder", tools(add)).with_icon(IconId::Plus);
        return ToolTabVm::Empty(EmptyVm::new("No holder").with_action(add));
    };
    let remove = draft_with(draft, |tool| tool.holder = None);
    let remove = action(state, "Remove Holder", tools(remove)).with_icon(IconId::Trash2);
    let words = |label: &str, f, value: Option<&str>| text(draft, label, ToolField::Holder(f), value);
    let fields = vec![
        words("Name", HolderField::Name, holder.name.as_deref()),
        words("Vendor", HolderField::Vendor, holder.vendor.as_deref()),
        words("Product ID", HolderField::ProductId, holder.product_id.as_deref()),
        number(
            draft,
            "Gauge Length",
            ToolField::Holder(HolderField::GaugeLength),
            holder.gauge_length,
            ToolUnit::Millimeters,
        ),
        words("Product URL", HolderField::ProductLink, holder.product_link.as_deref()),
    ];
    ToolTabVm::Groups(vec![
        FieldGroupVm::titled("Holder", fields).with_action(remove),
        segments(state, draft, SegmentPart::Holder),
    ])
}

fn post_processor(state: &AppState, draft: &Arc<Tool>) -> FieldGroupVm {
    let post = &draft.post_process;
    FieldGroupVm::new(vec![
        integer(draft, "Tool Number", ToolField::Post(PostField::Number), post.number),
        integer(draft, "Length Offset", ToolField::Post(PostField::LengthOffset), post.length_offset),
        flag(
            state,
            draft,
            "Manual Tool Change",
            ToolField::Post(PostField::ManualToolChange),
            post.manual_tool_change,
        ),
        text(draft, "Post Comment", ToolField::Post(PostField::Comment), post.comment.as_deref()),
    ])
}

// ---------------------------------------------------------------------------------------------
// Shared with the Tools tab

/// What a tool card of a setup's table emits: the tool library, choosing the tool for `number`.
pub(super) fn assign_action(state: &AppState, plate: &SetupId, number: Option<i64>) -> ActionVm {
    action(state, "Assign Tool", tools(ToolsCmd::Assign { setup: plate.clone(), number }))
}

/// The picture of a tool's shape; None without a cutting diameter.
pub(super) fn picture(tool: &Tool) -> Option<ToolPictureVm> {
    tool_shape(tool).map(ToolPictureVm::from)
}
