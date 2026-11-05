//! The tool library dialog's view model, and the tool picture it and the tool cards draw.

use std::sync::Arc;

use openspindle_app::{Command, ToolTab, ToolsCmd};
use openspindle_ports::host::LibraryEntry;
use openspindle_ports::tools::ProbeTouch;
use openspindle_ports::{Handedness, ProbeProfile, Tool, ToolKind};

use crate::icon::IconId;

use super::{
    ActionVm, AlertVm, Availability, CellVm, EmptyVm, FieldGroupVm, HeaderVm, ItemRowVm, LoadingVm, MediaVm,
    SelectFieldVm, StatusLineVm, TableColumnVm, TableRowVm, TextFieldVm, ToggleGroupVm,
};

/// The tool library: the list of library and catalog tools, the edited tool, and choosing one.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolLibraryVm {
    /// "Tool Library", drawn by the dialog host with its close.
    pub header: HeaderVm,
    /// What the host's X and Escape do ("Close").
    pub close: ActionVm,
    /// "New Tool", "Import File", "Export".
    pub new_tool: ActionVm,
    pub import: ActionVm,
    pub export: ActionVm,
    /// All Catalogs, each packaged catalog, Library.
    pub catalogs: SelectFieldVm,
    /// "Loading catalogs…" while they are read: the user's own tools stay usable meanwhile.
    pub catalogs_loading: Option<LoadingVm>,
    /// Why some catalogs could not be read, with Retry.
    pub catalogs_error: Option<AlertVm>,
    /// "Save changes to …?" with Cancel, Discard and Save, while an action waits on it.
    pub pending: Option<AlertVm>,
    /// The list's search, sent as it is typed.
    pub search: TextFieldVm,
    /// The type filter: All types, then each type.
    pub kinds: SelectFieldVm,
    /// The shank filter: All shanks, then each size.
    pub shanks: SelectFieldVm,
    /// The table's heads, "Tool", "Ø mm", "Shank mm", "Flutes": each sorts by itself.
    pub columns: Vec<TableColumnVm>,
    pub rows: ToolRowsVm,
    /// "No tools in this library" / "No matching tools" when nothing is listed.
    pub empty: Option<EmptyVm>,
    /// "Undo Delete", after a deletion.
    pub undo_delete: Option<ActionVm>,
    /// The edited tool; "Select or create a tool" without one.
    pub editor: Option<ToolEditorVm>,
    pub empty_editor: EmptyVm,
    /// Import or export failures, bulleted.
    pub errors: Option<AlertVm>,
    /// The latest import's notes.
    pub import_notes: Vec<String>,
    /// "3 import notes": shows and hides them.
    pub notes_label: String,
    /// The latest outcome: "Saved".
    pub status: Option<StatusLineVm>,
    /// "Importing library…", "Exporting library…", in place of the status while it runs.
    pub busy: Option<LoadingVm>,
    /// "Save Changes", and "Use Tool" (or "Load Tool") while the library is opened to choose one.
    pub save: ActionVm,
    pub use_tool: Option<ActionVm>,
}

/// The listed tools: the merged entries and which of them show, in order. Rows are made as they
/// are drawn, so a long list costs only the rows in view.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolRowsVm {
    pub(crate) entries: Arc<[LibraryEntry]>,
    pub(crate) shown: Arc<[u32]>,
    /// The edited tool, the selected row.
    pub(crate) editing: Option<String>,
    /// The tool in use (the setup's when assigning, else the default), marked with a check.
    pub(crate) in_use: Option<String>,
    /// Whether a row can be chosen now, and why not.
    pub choose: Availability,
    /// Whether a row's Duplicate and Delete are refused now (a library file is read or
    /// written, the catalogs load), and why.
    pub(crate) busy: Availability,
    /// The editor holds unsaved changes: only the edited row's actions run.
    pub(crate) dirty: bool,
    /// How many tools the library holds of its own.
    pub(crate) library_len: usize,
}

impl ToolRowsVm {
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The `index`th row shown: the tool's picture, its name over its type and vendor (checked
    /// while it is in use), and its measurements. Choosing it opens it in the editor; Duplicate
    /// and Delete show on its hover and in its menu.
    pub fn row(&self, index: usize) -> Option<TableRowVm> {
        let entry = self.entries.get(*self.shown.get(index)? as usize)?;
        let tool = &entry.tool;
        let details = match tool.vendor.as_deref().filter(|vendor| !vendor.is_empty()) {
            Some(vendor) => format!("{} · {vendor}", kind_label(tool.kind.name())),
            None => kind_label(tool.kind.name()),
        };
        let selected = self.editing.as_deref() == Some(tool.id.as_str());
        let id = &tool.id;
        let own = entry.catalog.is_none();
        let unsaved = (self.dirty && !selected).then_some(UNSAVED_FIRST);
        // Another row's action first opens that row, then runs on it.
        let on_row = |label: &str, cmd: ToolsCmd, refused: Option<&str>| {
            let first = match selected {
                true => Command::Tools(cmd.clone()),
                false => Command::Tools(ToolsCmd::Select(id.clone())),
            };
            let mut action = ActionVm::new(label, first, self.busy.clone());
            if !selected {
                action = action.then(Command::Tools(cmd));
            }
            match action.availability.allowed {
                true => action.refused_for(refused.or(unsaved)),
                false => action,
            }
        };
        let delete_refusal = match (own, self.library_len > 1) {
            (false, _) => Some("Catalog tools can't be deleted."),
            (true, false) => Some("A library's last tool can't be deleted."),
            (true, true) => None,
        };
        let picture = crate::tool_shape::tool_shape(tool).map(ToolPictureVm::from);
        let cells = vec![
            CellVm::Media(MediaVm::Tool(picture)),
            CellVm::Titled {
                title: tool.name.clone(),
                description: details,
                checked: self.in_use.as_deref() == Some(tool.id.as_str()),
            },
            CellVm::Numeric(listed_millimeters(tool.diameter)),
            CellVm::Numeric(listed_millimeters(tool.geometry.shank_diameter)),
            CellVm::Numeric(tool.flutes.map(|n| n.to_string()).unwrap_or_default()),
        ];
        let row = TableRowVm::new(tool.id.clone(), cells)
            .with_selected(selected)
            .with_action(on_row("Duplicate", ToolsCmd::Duplicate, None).with_icon(IconId::Copy))
            .with_action(on_row("Delete", ToolsCmd::Delete, delete_refusal).with_icon(IconId::Trash2));
        if selected {
            return Some(row);
        }
        // Choosing a row is refused as choosing any is (while a library file is read or written).
        let choose = ActionVm::new(
            tool.name.clone(),
            Command::Tools(ToolsCmd::Select(tool.id.clone())),
            self.choose.clone(),
        );
        Some(row.with_open(choose))
    }
}

/// "flat end mill" → "Flat End Mill".
pub(crate) fn kind_label(kind: &str) -> String {
    let mut label = String::with_capacity(kind.len());
    let mut start = true;
    for character in kind.chars() {
        match start && character.is_alphanumeric() {
            true => label.extend(character.to_uppercase()),
            false => label.push(character),
        }
        start = !(character.is_alphanumeric() || character == '_');
    }
    label
}

/// Millimetres as the tool library shows them: three decimals, ungrouped; blank unknown.
pub(crate) fn millimeters(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => three_decimals(v),
        _ => String::new(),
    }
}

/// Millimetres in the list's cells: three decimals; empty when unknown.
fn listed_millimeters(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => three_decimals(v),
        _ => String::new(),
    }
}

/// Why another row's action waits.
const UNSAVED_FIRST: &str = "Save or discard the changes first.";

/// Three decimals, the half up as the number format rounds its decimal digits (1.5875 →
/// "1.588", where the binary value alone would give "1.587").
pub(crate) fn three_decimals(value: f64) -> String {
    format!("{:.3}", (value * 1000.0).round() / 1000.0)
}

// ---------------------------------------------------------------------------------------------
// The editor

/// The edited tool: its header, tabs and the active tab's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolEditorVm {
    /// Its name, else "Name of Tool".
    pub title: String,
    /// "General", "Geometry", …: each opens itself.
    pub tabs: ToggleGroupVm,
    pub tab: ToolTab,
    /// Whether the fields can be changed now: not while an import or export is under way.
    pub editable: Availability,
    pub content: ToolTabVm,
    /// The tool drawn from the editor's values.
    pub picture: Option<ToolPictureVm>,
}

/// The active tab's fields. A catalog's tool shows them as readings, the ones it holds.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolTabVm {
    /// Groups of fields, one under the other: General, Geometry, the shaft's segments, the
    /// holder with its segments, Post Processor.
    Groups(Vec<FieldGroupVm>),
    Presets(Box<CuttingPresetsVm>),
    /// No holder, with Add Holder.
    Empty(EmptyVm),
}

/// The cutting presets: the group row with Add at its end, a row per preset with Duplicate and
/// Delete on its hover and in its menu, and the fields of each preset.
#[derive(Clone, Debug, PartialEq)]
pub struct CuttingPresetsVm {
    /// "Cutting Presets", with Add Preset.
    pub heading: FieldGroupVm,
    /// "No cutting presets"; None where a catalog's tool shows none.
    pub empty: Option<EmptyVm>,
    /// A row per preset, by position.
    pub rows: Vec<ItemRowVm>,
    /// Each preset's fields, by position.
    pub fields: Vec<FieldGroupVm>,
}

/// The unit of a tool's measurement: what it shows after the number and the decimals it keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolUnit {
    Millimeters,
    Degrees,
    Rpm,
    MetersPerMinute,
    MillimetersPerMinute,
    MillimetersPerTooth,
    MillimetersPerRevolution,
}

impl ToolUnit {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Millimeters => "mm",
            Self::Degrees => "°",
            Self::Rpm => "rpm",
            Self::MetersPerMinute => "m/min",
            Self::MillimetersPerMinute => "mm/min",
            Self::MillimetersPerTooth => "mm/tooth",
            Self::MillimetersPerRevolution => "mm/rev",
        }
    }

    /// Lengths and angles keep three decimals; the rest show what is given.
    pub(crate) fn decimals(self) -> Option<usize> {
        match self {
            Self::Millimeters | Self::Degrees => Some(super::MEASUREMENT_DECIMALS),
            _ => None,
        }
    }
}

/// Where a tool field's committed value goes: the draft with it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolTarget {
    pub(crate) field: ToolField,
    pub(crate) draft: Arc<Tool>,
}

impl ToolTarget {
    /// The draft with `value`; None when it changes nothing or the field takes no such value.
    pub(crate) fn command(&self, value: FieldValue<'_>) -> Option<Command> {
        let mut tool = (*self.draft).clone();
        self.field.set(&mut tool, value)?;
        (tool != *self.draft).then(|| Command::Tools(ToolsCmd::Draft(Box::new(tool))))
    }
}

/// A committed value of a tool field: a text (trimmed), or a number (None for an emptied one),
/// rounded and in range as its field takes it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FieldValue<'a> {
    Text(&'a str),
    Number(Option<f64>),
}

impl FieldValue<'_> {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Number(_) => None,
        }
    }

    fn number(&self) -> Option<Option<f64>> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(_) => None,
        }
    }

    fn integer(&self) -> Option<Option<i64>> {
        self.number().map(|value| value.map(|v| v as i64))
    }
}

/// A field of a tool, for the editor's field view models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ToolField {
    Name,
    Kind,
    Touches,
    Pointer,
    Grade,
    Coating,
    Vendor,
    ProductId,
    ProductLink,
    VendorDescription,
    Notes,
    Diameter,
    Flutes,
    Geometry(GeometryField),
    Preset(usize, PresetField),
    Holder(HolderField),
    Segment(SegmentPart, usize, SegmentField),
    Post(PostField),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GeometryField {
    MaxDiameter,
    ShankDiameter,
    FluteLength,
    OverallLength,
    BodyLength,
    ShoulderLength,
    ShoulderDiameter,
    AssemblyGaugeLength,
    Handedness,
    CoolantThrough,
    CornerRadius,
    UpperRadius,
    TipDiameter,
    TipLength,
    PointAngle,
    TaperAngle,
    TaperedTip,
    Teeth,
    ThreadPitchMin,
    ThreadPitchMax,
    ThreadProfileAngle,
    ThreadTip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PresetField {
    Name,
    Material,
    Description,
    Rpm,
    RampRpm,
    CuttingSpeed,
    RampAngle,
    FeedRate,
    PlungeFeed,
    RampFeed,
    LeadInFeed,
    LeadOutFeed,
    TransitionFeed,
    RetractFeed,
    FeedPerTooth,
    FeedPerRevolution,
    UseFeedPerRevolution,
    Coolant,
    Stepover,
    UseStepover,
    Stepdown,
    UseStepdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HolderField {
    Name,
    Vendor,
    ProductId,
    GaugeLength,
    ProductLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SegmentPart {
    Shaft,
    Holder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SegmentField {
    Height,
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PostField {
    Number,
    LengthOffset,
    ManualToolChange,
    Comment,
}

/// Text as an optional value: None when blank.
fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn segment(tool: &mut Tool, part: SegmentPart, index: usize) -> Option<&mut openspindle_ports::ToolSegment> {
    match part {
        SegmentPart::Shaft => tool.shaft.segments.get_mut(index),
        SegmentPart::Holder => tool.holder.as_mut()?.segments.get_mut(index),
    }
}

impl ToolField {
    /// Whether an emptied text clears it: every text but a name and a tool type.
    pub(crate) fn clearable(self) -> bool {
        !matches!(self, Self::Name | Self::Kind | Self::Preset(_, PresetField::Name))
    }

    /// Sets the field from typed text; None when the text does not read as its value.
    pub(crate) fn set(self, tool: &mut Tool, value: FieldValue<'_>) -> Option<()> {
        let geometry = &mut tool.geometry;
        match self {
            Self::Name => tool.name = value.text()?.to_owned(),
            Self::Kind => {
                let text = value.text()?;
                tool.kind = ToolKind::of(text);
                // Only a probe has a profile: a tool that becomes one starts with the default.
                let probe = tool.kind == ToolKind::Probe;
                match (probe, tool.probe.is_some()) {
                    (true, false) => tool.probe = Some(ProbeProfile { touch: ProbeTouch::Z, pointer: false }),
                    (false, true) => tool.probe = None,
                    _ => {}
                }
            }
            Self::Grade => tool.grade = optional(value.text()?),
            Self::Coating => tool.coating = optional(value.text()?),
            Self::Vendor => tool.vendor = optional(value.text()?),
            Self::ProductId => tool.product_id = optional(value.text()?),
            Self::ProductLink => tool.product_link = optional(value.text()?),
            Self::VendorDescription => tool.vendor_description = optional(value.text()?),
            Self::Notes => tool.notes = optional(value.text()?),
            Self::Diameter => tool.diameter = value.number()?,
            Self::Flutes => tool.flutes = value.integer()?,
            Self::Touches | Self::Pointer => return None,
            Self::Geometry(field) => match field {
                GeometryField::MaxDiameter => geometry.max_diameter = value.number()?,
                GeometryField::ShankDiameter => geometry.shank_diameter = value.number()?,
                GeometryField::FluteLength => geometry.flute_length = value.number()?,
                GeometryField::OverallLength => geometry.overall_length = value.number()?,
                GeometryField::BodyLength => geometry.body_length = value.number()?,
                GeometryField::ShoulderLength => geometry.shoulder_length = value.number()?,
                GeometryField::ShoulderDiameter => geometry.shoulder_diameter = value.number()?,
                GeometryField::AssemblyGaugeLength => geometry.assembly_gauge_length = value.number()?,
                GeometryField::CornerRadius => geometry.corner_radius = value.number()?,
                GeometryField::UpperRadius => geometry.upper_radius = value.number()?,
                GeometryField::TipDiameter => geometry.tip_diameter = value.number()?,
                GeometryField::TipLength => geometry.tip_length = value.number()?,
                GeometryField::PointAngle => geometry.point_angle = value.number()?.map(|a| a.min(180.0)),
                GeometryField::TaperAngle => geometry.taper_angle = value.number()?.map(|a| a.min(90.0)),
                GeometryField::TaperedTip => geometry.tapered_tip = optional(value.text()?),
                GeometryField::Teeth => geometry.number_of_teeth = value.integer()?,
                GeometryField::ThreadPitchMin => geometry.thread_pitch_min = value.number()?,
                GeometryField::ThreadPitchMax => geometry.thread_pitch_max = value.number()?,
                GeometryField::ThreadProfileAngle => {
                    geometry.thread_profile_angle = value.number()?.map(|a| a.min(180.0))
                }
                GeometryField::ThreadTip => geometry.thread_tip = optional(value.text()?),
                GeometryField::Handedness | GeometryField::CoolantThrough => return None,
            },
            Self::Preset(index, field) => {
                let preset = tool.presets.get_mut(index)?;
                match field {
                    PresetField::Name => preset.name = value.text()?.to_owned(),
                    PresetField::Material => preset.material = optional(value.text()?),
                    PresetField::Description => preset.description = optional(value.text()?),
                    PresetField::Coolant => preset.coolant = optional(value.text()?),
                    PresetField::Rpm => preset.rpm = value.number()?,
                    PresetField::RampRpm => preset.ramp_rpm = value.number()?,
                    PresetField::CuttingSpeed => preset.cutting_speed = value.number()?,
                    PresetField::RampAngle => preset.ramp_angle = value.number()?.map(|a| a.min(180.0)),
                    PresetField::FeedRate => preset.feed_rate = value.number()?,
                    PresetField::PlungeFeed => preset.plunge_feed = value.number()?,
                    PresetField::RampFeed => preset.ramp_feed = value.number()?,
                    PresetField::LeadInFeed => preset.lead_in_feed = value.number()?,
                    PresetField::LeadOutFeed => preset.lead_out_feed = value.number()?,
                    PresetField::TransitionFeed => preset.transition_feed = value.number()?,
                    PresetField::RetractFeed => preset.retract_feed = value.number()?,
                    PresetField::FeedPerTooth => preset.feed_per_tooth = value.number()?,
                    PresetField::FeedPerRevolution => preset.feed_per_revolution = value.number()?,
                    PresetField::Stepover => preset.stepover = value.number()?,
                    PresetField::Stepdown => preset.stepdown = value.number()?,
                    PresetField::UseFeedPerRevolution
                    | PresetField::UseStepover
                    | PresetField::UseStepdown => {
                        return None;
                    }
                }
            }
            Self::Holder(field) => {
                let holder = tool.holder.as_mut()?;
                match field {
                    HolderField::Name => holder.name = optional(value.text()?),
                    HolderField::Vendor => holder.vendor = optional(value.text()?),
                    HolderField::ProductId => holder.product_id = optional(value.text()?),
                    HolderField::ProductLink => holder.product_link = optional(value.text()?),
                    HolderField::GaugeLength => holder.gauge_length = value.number()?,
                }
            }
            Self::Segment(part, index, field) => {
                let number = value.number()?;
                let segment = segment(tool, part, index)?;
                match field {
                    SegmentField::Height => segment.height = number,
                    SegmentField::Upper => segment.upper_diameter = number,
                    SegmentField::Lower => segment.lower_diameter = number,
                }
            }
            Self::Post(field) => {
                let post = &mut tool.post_process;
                match field {
                    PostField::Number => post.number = value.integer()?,
                    PostField::LengthOffset => post.length_offset = value.integer()?,
                    PostField::Comment => post.comment = optional(value.text()?),
                    PostField::ManualToolChange => return None,
                }
            }
        }
        Some(())
    }

    /// Sets a flag field.
    pub(crate) fn set_flag(self, tool: &mut Tool, on: bool) {
        match self {
            Self::Pointer => {
                if let Some(probe) = tool.probe.as_mut() {
                    probe.pointer = on;
                }
            }
            Self::Geometry(GeometryField::CoolantThrough) => tool.geometry.coolant_through = Some(on),
            Self::Preset(position, field) => {
                if let Some(preset) = tool.presets.get_mut(position) {
                    match field {
                        PresetField::UseFeedPerRevolution => preset.use_feed_per_revolution = Some(on),
                        PresetField::UseStepover => preset.use_stepover = Some(on),
                        PresetField::UseStepdown => preset.use_stepdown = Some(on),
                        _ => {}
                    }
                }
            }
            Self::Post(PostField::ManualToolChange) => tool.post_process.manual_tool_change = Some(on),
            _ => {}
        }
    }

    /// Sets a choice field to its `index`th choice.
    pub(crate) fn set_choice(self, tool: &mut Tool, index: usize) {
        match self {
            Self::Touches => {
                if let Some(probe) = tool.probe.as_mut() {
                    probe.touch = match index {
                        0 => ProbeTouch::Z,
                        _ => ProbeTouch::Xyz,
                    };
                }
            }
            Self::Geometry(GeometryField::Handedness) => {
                tool.geometry.handedness = match index {
                    0 => Some(Handedness::Right),
                    1 => Some(Handedness::Left),
                    _ => None,
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pictures

/// A tool drawn from its dimensions: a solid of revolution, its outlines from the axis at their
/// bottom to the axis at their top. Millimetres, heights above the tip.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolPictureVm {
    /// From the tip up: the flutes, then the shaft.
    pub parts: Vec<ToolPartVm>,
    /// The top's height above the tip.
    pub length: f32,
    /// The widest radius of any part.
    pub radius: f32,
    /// Where the shank starts (above the cutting end and its shoulder), for pictures framed on
    /// the cutting end.
    pub shank_start: f32,
    /// The shank's radius.
    pub shank: f32,
}

/// One part of a tool picture: the flutes (drawn in the cut colour) or the shaft.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolPartVm {
    pub cutting: bool,
    /// (radius, height) points.
    pub outline: Vec<[f32; 2]>,
}

impl From<crate::tool_shape::ToolShape> for ToolPictureVm {
    fn from(shape: crate::tool_shape::ToolShape) -> Self {
        Self {
            parts: shape
                .parts
                .into_iter()
                .map(|part| ToolPartVm {
                    cutting: part.role == crate::tool_shape::ToolPartRole::Flutes,
                    outline: part.outline.into_iter().map(|[r, h]| [r as f32, h as f32]).collect(),
                })
                .collect(),
            length: shape.length as f32,
            radius: shape.radius as f32,
            shank_start: shape.shank_start as f32,
            shank: shape.shank as f32,
        }
    }
}
