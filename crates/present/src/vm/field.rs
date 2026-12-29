//! The fields every screen types into, one shape each: a number field (`CoordinateInput`,
//! `MeasurementInput`) and a row of them along axes, a text field (`Input`), the button that sends
//! what was typed beside it, X, Y and Z as a value shows them, and the field rows and groups a
//! panel, a card or a form is made of.
//!
//! Each field carries what committing a value emits; the target that builds it is private, so
//! rounding, the range and the trim are decided here and nowhere else.

use openspindle_app::{Command, JobCmd};
use openspindle_ports::{Axis, Edit, OperationId, SavedPositionId, SetupId};

use crate::icon::IconId;
use crate::vm::Availability;

// ---------------------------------------------------------------------------------------------
// Number field

/// The decimals a measurement shows and rounds to (a micrometre, a thousandth of a degree).
pub(crate) const MEASUREMENT_DECIMALS: usize = 3;

/// What a typed number is as a field's value: the value (None for an emptied one), or why the
/// field takes no such value.
pub type NumberInput = Result<Option<f64>, String>;

/// A labelled number field, explained on its label: its axis letter and unit in the field, its
/// value (None while it is empty), the range it takes, and what committing a value emits.
/// Disabled, it says why.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberFieldVm {
    /// What names it and salts its id: a parameter's key, or its label where it has no other.
    pub key: String,
    /// Its label and accessible name ("Clearance", "Anchor 3 X").
    pub label: String,
    pub hint: Option<String>,
    /// Its letter led in the axis' colour.
    pub axis: Option<Axis>,
    /// "mm", "°", "%".
    pub unit: Option<String>,
    pub value: Option<f64>,
    /// Shown while it is empty.
    pub placeholder: String,
    /// The least and most it takes; a value outside is refused.
    pub range: Option<(f64, f64)>,
    /// Whole numbers only.
    pub integer: bool,
    /// An emptied field clears it; otherwise emptying it is refused.
    pub optional: bool,
    /// The decimals it shows and rounds to; None shows a number as it is.
    pub decimals: Option<usize>,
    pub availability: Availability,
    /// Why a value outside the range, or none, is refused.
    out_of_range: Option<String>,
    required: Option<String>,
    /// Values in its range it refuses, each with why.
    refused: Vec<(f64, String)>,
    target: NumberTarget,
}

impl NumberFieldVm {
    /// A measurement field (three decimals) labelled `label`, showing `value`, enabled, whose
    /// committed value goes to `target`.
    pub(crate) fn new(label: impl Into<String>, value: Option<f64>, target: NumberTarget) -> Self {
        let label = label.into();
        Self {
            key: label.clone(),
            label,
            hint: None,
            axis: None,
            unit: None,
            value,
            placeholder: String::new(),
            range: None,
            integer: false,
            optional: false,
            decimals: Some(MEASUREMENT_DECIMALS),
            availability: Availability::allowed(),
            out_of_range: None,
            required: None,
            refused: Vec::new(),
            target,
        }
    }

    /// A field whose value is sent with a button beside it (its owner's [`SubmitVm`]) or kept by
    /// the UI: committing it emits nothing.
    pub(crate) fn typed(label: impl Into<String>, value: Option<f64>) -> Self {
        Self::new(label, value, NumberTarget::Typed)
    }

    pub(crate) fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }

    pub(crate) fn with_hint(mut self, hint: Option<impl Into<String>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }

    pub(crate) fn with_axis(mut self, axis: Option<Axis>) -> Self {
        self.axis = axis;
        self
    }

    pub(crate) fn with_unit(mut self, unit: Option<impl Into<String>>) -> Self {
        self.unit = unit.map(Into::into);
        self
    }

    pub(crate) fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub(crate) fn with_range(mut self, range: Option<(f64, f64)>) -> Self {
        self.range = range;
        self
    }

    /// Whole numbers only, shown without decimals.
    pub(crate) fn whole(mut self, integer: bool) -> Self {
        self.integer = integer;
        if integer {
            self.decimals = Some(0);
        }
        self
    }

    pub(crate) fn optional(mut self, optional: bool) -> Self {
        self.optional = optional;
        self
    }

    pub(crate) fn with_decimals(mut self, decimals: Option<usize>) -> Self {
        self.decimals = decimals;
        self
    }

    pub(crate) fn with_availability(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }

    /// Refused for `reason` when there is one.
    pub(crate) fn locked(mut self, reason: Option<impl Into<String>>) -> Self {
        if let Some(reason) = reason {
            self.availability = Availability::unavailable(reason);
        }
        self
    }

    /// What it says for a value outside its range and for none.
    pub(crate) fn with_problems(
        mut self,
        out_of_range: impl Into<String>,
        required: impl Into<String>,
    ) -> Self {
        self.out_of_range = Some(out_of_range.into());
        self.required = Some(required.into());
        self
    }

    /// Values in its range it refuses, each with why.
    pub(crate) fn with_refused(mut self, refused: Vec<(f64, String)>) -> Self {
        self.refused = refused;
        self
    }

    /// Whether it can be typed into now.
    pub fn enabled(&self) -> bool {
        self.availability.allowed
    }

    /// Its value as it shows it.
    pub fn text(&self) -> String {
        self.text_of(self.value)
    }

    /// `value` as the field shows it: its decimals, without the sign of a value that rounds to
    /// zero ("0.000", never "-0.000"); empty for none.
    pub fn text_of(&self, value: Option<f64>) -> String {
        let Some(value) = value else { return String::new() };
        let text = match self.decimals {
            Some(decimals) => format!("{value:.decimals$}"),
            None => format!("{value}"),
        };
        match text.strip_prefix('-') {
            Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
            _ => text,
        }
    }

    /// What `typed` (a number, or None for an emptied field) is as its value: whole for an
    /// integer field, rounded to its decimals otherwise; why not when it is outside its range,
    /// or empty and not optional.
    pub fn take(&self, typed: Option<f64>) -> NumberInput {
        let Some(typed) = typed.filter(|typed| typed.is_finite()) else {
            return match self.optional {
                true => Ok(None),
                false => Err(self.required.clone().unwrap_or_else(|| ENTER_A_NUMBER.to_owned())),
            };
        };
        let value = match (self.integer, self.decimals) {
            (true, _) => typed.round(),
            (false, Some(decimals)) => {
                let scale = 10f64.powi(i32::try_from(decimals).unwrap_or(i32::MAX));
                (typed * scale).round() / scale
            }
            (false, None) => typed,
        } + 0.0;
        match self.range {
            Some((min, max)) if !(min..=max).contains(&value) => {
                Err(self.out_of_range.clone().unwrap_or_else(|| {
                    format!("Enter a number from {} to {}.", self.text_of(Some(min)), self.text_of(Some(max)))
                }))
            }
            _ => match self.refused.iter().find(|(refused, _)| *refused == value) {
                Some((_, reason)) => Err(reason.clone()),
                None => Ok(Some(value)),
            },
        }
    }

    /// What committing `typed` emits: nothing while it is disabled, when it takes no such value
    /// or when it shows as the value it has (a value left as shown keeps the stored one).
    pub fn commands(&self, typed: Option<f64>) -> Vec<Command> {
        let Ok(value) = self.take(typed) else { return Vec::new() };
        if !self.enabled() || self.text_of(value) == self.text() {
            return Vec::new();
        }
        self.target.commands(value, self.integer)
    }
}

/// Why an empty field that needs a number is refused.
const ENTER_A_NUMBER: &str = "Enter a number.";

/// Where a number field's committed value goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NumberTarget {
    /// Nowhere: it is sent with a button beside it, or kept by the UI.
    Typed,
    /// An operation's parameter.
    Operation(super::ParamTarget),
    /// The interactive flow's parameter.
    Flow(openspindle_ports::ParamKey),
    /// A PCB operation's setting.
    Pcb(super::PcbParamTarget),
    /// A work light preference.
    WorkLight(super::WorkLightTarget),
    /// One axis of an anchor's machine position being edited.
    AnchorDraft(super::AnchorDraftTarget),
    /// One axis of the device's bed offset.
    BedOffset(Box<super::BedOffsetTarget>),
    /// A jointed model of an occurrence, mm along it or degrees about it.
    Joint(super::JointTarget),
    /// A field of the tool being edited.
    Tool(super::ToolTarget),
    /// A number of a setup's tool table, which moves to the number committed.
    ToolNumber(super::ToolNumberTarget),
    /// A number of a model in its document.
    Model(super::ModelFieldTarget),
    /// A number of a material in the Material editor.
    Material(Box<super::MaterialFieldTarget>),
    /// The line Run starts from.
    StartLine,
    /// A number of an occurrence's relation.
    Relation(Box<super::RelationTarget>),
}

impl NumberTarget {
    fn commands(&self, value: Option<f64>, integer: bool) -> Vec<Command> {
        let command = match self {
            Self::Typed => None,
            Self::Operation(target) => {
                super::flow::param_value(value, integer, true).map(|value| target.command(value))
            }
            Self::Flow(key) => super::flow::param_value(value, integer, true)
                .map(|value| Command::Flow(openspindle_app::FlowCmd::Value { key: key.clone(), value })),
            Self::Pcb(target) => value.map(|value| target.command(value)),
            Self::WorkLight(target) => return value.map(|value| target.commands(value)).unwrap_or_default(),
            Self::AnchorDraft(target) => value.map(|value| target.command(value)),
            Self::BedOffset(target) => return value.map(|value| target.commands(value)).unwrap_or_default(),
            Self::Joint(target) => value.map(|value| target.command(value)),
            Self::Tool(target) => target.command(super::FieldValue::Number(value)),
            Self::ToolNumber(target) => value.map(|value| target.command(value)),
            Self::Model(target) => value.and_then(|value| target.number(value)),
            Self::Material(target) => value.and_then(|value| target.number(value)),
            Self::Relation(target) => value.and_then(|value| target.command(value)),
            Self::StartLine => Some(Command::Job(JobCmd::StartLine(value.map(|value| value as u64)))),
        };
        command.into_iter().collect()
    }
}

/// Number fields along axes in one row (`grid grid-cols-N`), under one label explained by its
/// hint: an offset, a rotation, a position.
#[derive(Clone, Debug, PartialEq)]
pub struct AxesFieldVm {
    /// "Offset", "Rotation", "Anchor 1 on machine".
    pub label: String,
    pub hint: Option<String>,
    /// One per axis, in order.
    pub fields: Vec<NumberFieldVm>,
}

// ---------------------------------------------------------------------------------------------
// Text field

/// A text field: its label, value, placeholder and whether it can be typed into now, and what
/// committing a text emits (Enter, or the field losing focus). A committed text is trimmed, and
/// an empty one refused unless the field may be cleared; a search sends what is typed as it is
/// typed.
#[derive(Clone, Debug, PartialEq)]
pub struct TextFieldVm {
    /// Its label, accessible name and the salt of its id ("Name", "Anchor 3 name").
    pub label: String,
    pub hint: Option<String>,
    pub value: String,
    pub placeholder: String,
    pub availability: Availability,
    /// An emptied field commits an empty text (stores nothing).
    clearable: bool,
    /// It sends each change as it is typed (a search).
    live: bool,
    target: TextTarget,
}

impl TextFieldVm {
    /// A field labelled `label` showing `value`, enabled, whose committed text goes to `target`.
    pub(crate) fn new(label: impl Into<String>, value: impl Into<String>, target: TextTarget) -> Self {
        Self {
            label: label.into(),
            hint: None,
            value: value.into(),
            placeholder: String::new(),
            availability: Availability::allowed(),
            clearable: false,
            live: false,
            target,
        }
    }

    /// A search field: what is typed goes out as it is typed, untrimmed.
    pub(crate) fn search(label: impl Into<String>, value: impl Into<String>, target: TextTarget) -> Self {
        Self { live: true, clearable: true, ..Self::new(label, value, target) }
    }

    pub(crate) fn with_hint(mut self, hint: Option<impl Into<String>>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }

    pub(crate) fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Refused for `reason` when there is one.
    pub(crate) fn locked(mut self, reason: Option<impl Into<String>>) -> Self {
        if let Some(reason) = reason {
            self.availability = Availability::unavailable(reason);
        }
        self
    }

    /// An emptied field commits an empty text.
    pub(crate) fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }

    /// Whether it can be typed into now.
    pub fn enabled(&self) -> bool {
        self.availability.allowed
    }

    /// Whether it sends each change as it is typed (a search) rather than a committed text.
    pub fn live(&self) -> bool {
        self.live
    }

    /// What committing `typed` emits: trimmed, None when it is unchanged, empty and the field may
    /// not be cleared, or not a value it takes; a search's text as typed, when it changed.
    pub fn command(&self, typed: &str) -> Option<Command> {
        if !self.enabled() {
            return None;
        }
        let text = match self.live {
            true => typed,
            false => typed.trim(),
        };
        if text == self.value || (text.is_empty() && !self.clearable) {
            return None;
        }
        self.target.command(text)
    }
}

/// Where a text field's committed text goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TextTarget {
    /// A setup's, an operation's or a coordinate's name.
    Rename(RenameTarget),
    /// A group's name.
    Group(super::GroupTarget),
    /// The name the flow stores the found position under (empty for none).
    Store,
    /// The setup tree's search.
    TreeSearch,
    /// A Design document's tree's search.
    DesignSearch(openspindle_app::DocumentId),
    /// The tool library's search.
    ToolSearch,
    /// A text field of the tool being edited.
    Tool(super::ToolTarget),
    /// A text of a model in its document.
    Model(super::ModelFieldTarget),
    /// A text of a material in the Material editor.
    Material(Box<super::MaterialFieldTarget>),
}

/// `text` as a `#rrggbb` colour, lower case; None when it is not one (every colour field's rule).
pub(crate) fn hex_colour(text: &str) -> Option<String> {
    let colour = text.trim().to_ascii_lowercase();
    let hex =
        colour.len() == 7 && colour.starts_with('#') && colour.bytes().skip(1).all(|b| b.is_ascii_hexdigit());
    hex.then_some(colour)
}

impl TextTarget {
    fn command(&self, text: &str) -> Option<Command> {
        use openspindle_app::{FlowCmd, PrepareCmd, ToolsCmd};
        match self {
            Self::Rename(target) => Some(target.command(text)),
            Self::Group(target) => Some(target.command(text)),
            Self::Store => Some(Command::Flow(FlowCmd::StoreAs((!text.is_empty()).then(|| text.to_owned())))),
            Self::TreeSearch => Some(Command::Prepare(PrepareCmd::Search(text.to_owned()))),
            Self::DesignSearch(document) => Some(Command::Shell(openspindle_app::ShellCmd::Design {
                document: *document,
                cmd: openspindle_app::DesignCmd::Search(text.to_owned()),
            })),
            Self::ToolSearch => Some(Command::Tools(ToolsCmd::Search(text.to_owned()))),
            Self::Tool(target) => target.command(super::FieldValue::Text(text)),
            Self::Model(target) => target.text(text),
            Self::Material(target) => target.text(text),
        }
    }
}

impl TextFieldVm {
    /// A setup's name field.
    pub(crate) fn setup_name(plate: SetupId, value: String) -> Self {
        Self::new(NAME, value, TextTarget::Rename(RenameTarget::Setup(plate)))
            .with_placeholder("Name of Setup")
    }

    /// An operation's name field.
    pub(crate) fn operation_name(plate: SetupId, operation: OperationId, value: String) -> Self {
        let target = TextTarget::Rename(RenameTarget::Operation(plate, operation));
        Self::new(NAME, value, target).with_placeholder("Name of Operation")
    }

    /// An occurrence's name field.
    pub(crate) fn use_name(
        plate: SetupId,
        id: openspindle_ports::composition::NodeId,
        value: String,
    ) -> Self {
        let target = TextTarget::Rename(RenameTarget::Occurrence(plate, id));
        Self::new(NAME, value, target).with_placeholder("Name of Model")
    }

    /// A coordinate's name field.
    pub(crate) fn saved_position_name(coordinate: SavedPositionId, value: String) -> Self {
        let target = TextTarget::Rename(RenameTarget::SavedPosition(coordinate));
        Self::new(NAME, value.clone(), target).with_placeholder(value)
    }
}

/// A name field's label.
const NAME: &str = "Name";

/// Whose name a name field sets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RenameTarget {
    Setup(SetupId),
    /// An occurrence of a setup's assembly.
    Occurrence(SetupId, openspindle_ports::composition::NodeId),
    Operation(SetupId, OperationId),
    SavedPosition(SavedPositionId),
}

impl RenameTarget {
    fn command(&self, name: &str) -> Command {
        let name = name.to_owned();
        Command::Edit(match self {
            Self::Setup(plate) => Edit::RenameSetup { setup: plate.clone(), name },
            Self::Occurrence(plate, id) => Edit::Occurrence {
                setup: plate.clone(),
                edit: Box::new(openspindle_ports::composition::OccurrenceEdit::Rename {
                    id: id.clone(),
                    name,
                }),
                model: None,
            },
            Self::Operation(plate, operation) => {
                Edit::RenameOperation { setup: plate.clone(), operation: operation.clone(), name }
            }
            Self::SavedPosition(coordinate) => {
                Edit::SavedPositionRename { position: coordinate.clone(), name }
            }
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Submit

/// What a button sending typed input sends: why it cannot send an input (besides the button's
/// own availability), what it sends, and a label that names the input.
pub trait Submit {
    /// What it sends: a typed number, an address, a line, the programs chosen.
    type Input: ?Sized;

    /// Why `input` cannot be sent; None when it can.
    fn refusal(&self, input: &Self::Input) -> Option<String>;

    /// What sending `input` emits; None when it emits nothing.
    fn command(&self, input: &Self::Input) -> Option<Command>;

    /// The label for `input` when it names it ("Import 3 programs"); None keeps the button's.
    fn label(&self, _input: &Self::Input) -> Option<String> {
        None
    }
}

/// A button that sends what was typed beside it (Apply, Set, Save, Connect, Send): its label,
/// icon and tooltip; for an input, whether it may be pressed and what pressing it sends.
#[derive(Clone, Debug, PartialEq)]
pub struct SubmitVm<T> {
    pub label: String,
    pub icon: Option<IconId>,
    /// What it does, while it is available.
    pub tooltip: Option<String>,
    /// Whether it may be pressed at all, before its input is looked at.
    availability: Availability,
    target: T,
    /// What pressing it emits after its command, in order (close the dialog).
    then: Vec<Command>,
}

impl<T: Submit> SubmitVm<T> {
    pub(crate) fn new(label: impl Into<String>, availability: Availability, target: T) -> Self {
        Self { label: label.into(), icon: None, tooltip: None, availability, target, then: Vec::new() }
    }

    /// The same button, emitting `then` after its command.
    pub(crate) fn then(mut self, then: impl IntoIterator<Item = Command>) -> Self {
        self.then.extend(then);
        self
    }

    pub(crate) fn with_icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Whether it may be pressed at all, before its input is looked at, and why not: whether the
    /// fields that feed it take input.
    pub fn availability(&self) -> &Availability {
        &self.availability
    }

    /// Whether it may be pressed with `input`: as it may at all, then as the input allows.
    pub fn availability_for(&self, input: &T::Input) -> Availability {
        match (self.availability.allowed, self.target.refusal(input)) {
            (false, _) => self.availability.clone(),
            (true, Some(reason)) => Availability::unavailable(reason),
            (true, None) => Availability::allowed(),
        }
    }

    /// What pressing it with `input` emits, in order; nothing while it may not be pressed or the
    /// input makes no command.
    pub fn commands(&self, input: &T::Input) -> Vec<Command> {
        let command = self.availability_for(input).allowed.then(|| self.target.command(input)).flatten();
        match command {
            Some(command) => std::iter::once(command).chain(self.then.iter().cloned()).collect(),
            None => Vec::new(),
        }
    }

    /// Its label with `input`.
    pub fn label_for(&self, input: &T::Input) -> String {
        self.target.label(input).unwrap_or_else(|| self.label.clone())
    }

    /// What it sends, for the screen that owns it.
    pub(crate) fn target(&self) -> &T {
        &self.target
    }
}

// ---------------------------------------------------------------------------------------------
// X, Y and Z

/// X, Y and Z as a value shows them, three decimals ("-180.500"); a point without Z (an
/// anchor) has none.
#[derive(Clone, Debug, PartialEq)]
pub struct XyzVm {
    pub x: String,
    pub y: String,
    pub z: Option<String>,
}

impl XyzVm {
    /// Machine coordinates `[x, y, z]`, mm.
    pub(crate) fn of([x, y, z]: [f64; 3]) -> Self {
        Self { z: Some(crate::format::measurement(z)), ..Self::xy([x, y]) }
    }

    /// X and Y, without Z.
    pub(crate) fn xy([x, y]: [f64; 2]) -> Self {
        Self { x: crate::format::measurement(x), y: crate::format::measurement(y), z: None }
    }

    /// The values by axis, X first.
    pub fn axes(&self) -> Vec<(Axis, &str)> {
        let mut axes = vec![(Axis::X, self.x.as_str()), (Axis::Y, self.y.as_str())];
        if let Some(z) = &self.z {
            axes.push((Axis::Z, z.as_str()));
        }
        axes
    }
}

/// A labelled X/Y/Z value: "Work  X 12.000  Y 4.000  Z −1.000", in `unit` when it names one.
#[derive(Clone, Debug, PartialEq)]
pub struct XyzRowVm {
    /// "Work", "Machine", a point's name.
    pub label: String,
    pub value: XyzVm,
    pub unit: Option<String>,
}

/// One axis' readout (a DRO tile): its value large, led by the axis' letter, and the readings
/// under it, smaller ("Machine", "Origin").
#[derive(Clone, Debug, PartialEq)]
pub struct ReadoutVm {
    /// "Work": the value, led by its axis ([`super::ReadingLead::Axis`]); the tile is named by
    /// the label and the axis ("Work X").
    pub reading: super::ReadingVm,
    /// Under the value, one to a row.
    pub rows: Vec<super::ReadingVm>,
}

// ---------------------------------------------------------------------------------------------
// Field rows

/// A field row (`widgets::field_vm`): its label at the start, explained by its hint, its control
/// at the end, then the icon buttons that go with the control (a Pick's crosshair, an Undo). What
/// it holds decides the control. The label and hint are the control's own, so the row says them
/// once. How wide the control is belongs to the surface (every row of a panel, a card or a
/// dialog's form shares one control column), never to the row.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldVm {
    pub kind: FieldKindVm,
    /// Icon buttons after the control, in order, inside the row.
    pub end: Vec<super::ActionVm>,
}

impl FieldVm {
    /// A row holding `kind`, with nothing after it.
    pub fn new(kind: FieldKindVm) -> Self {
        Self { kind, end: Vec::new() }
    }

    /// The same row, `action` after its control.
    pub fn with_end(mut self, action: super::ActionVm) -> Self {
        self.end.push(action);
        self
    }

    /// The row's label: its control's.
    pub fn label(&self) -> &str {
        self.kind.label()
    }

    /// What the row's label explains in its tooltip.
    pub fn hint(&self) -> Option<&str> {
        self.kind.hint()
    }
}

/// What a field row holds, and so its control. Every kind carries its own label and hint.
#[derive(Clone, Debug, PartialEq)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum FieldKindVm {
    /// A line of text (`commit_text`).
    Text(TextFieldVm),
    /// Several lines of text; `code` sets them in the mono face (a configuration, a program).
    TextArea { field: TextFieldVm, code: bool },
    /// A number with its unit (`number_field`).
    Number(NumberFieldVm),
    /// Numbers along axes in one row, each led by its letter (`axes_field`).
    Axes(AxesFieldVm),
    /// One of a set of choices (`select_field`).
    Select(super::SelectFieldVm),
    /// A flag: its checkbox at the row's end (`check_field`).
    Check(super::ToggleVm),
    /// A genuine on/off state (the vacuum, the work light): its switch at the row's end
    /// (`toggle_row`).
    Switch(super::ToggleVm),
    /// A set of flags under one label (`check_list`).
    Checks(super::CheckListVm),
    /// A button, the row's label naming what it acts on.
    Action { label: String, hint: Option<String>, action: super::ActionVm },
    /// A value that is only shown: "File  board.gbr".
    Reading(super::ReadingVm),
    /// X, Y and Z that are only shown (`xyz_row`).
    Xyz(XyzRowVm),
    /// A tool as its card shows it, which assigns it.
    Tool { label: String, card: super::ToolCardVm },
}

impl FieldKindVm {
    /// Its label.
    pub fn label(&self) -> &str {
        match self {
            Self::Text(field) | Self::TextArea { field, .. } => &field.label,
            Self::Number(field) => &field.label,
            Self::Axes(axes) => &axes.label,
            Self::Select(select) => &select.label,
            Self::Check(toggle) | Self::Switch(toggle) => &toggle.label,
            Self::Checks(checks) => checks.label,
            Self::Action { label, .. } => label,
            Self::Reading(reading) => &reading.label,
            Self::Xyz(xyz) => &xyz.label,
            Self::Tool { label, .. } => label,
        }
    }

    /// What its label explains.
    pub fn hint(&self) -> Option<&str> {
        match self {
            Self::Text(field) | Self::TextArea { field, .. } => field.hint.as_deref(),
            Self::Number(field) => field.hint.as_deref(),
            Self::Axes(axes) => axes.hint.as_deref(),
            Self::Select(select) => select.hint.as_deref(),
            Self::Check(toggle) | Self::Switch(toggle) => toggle.hint.as_deref(),
            Self::Action { hint, .. } => hint.as_deref(),
            Self::Reading(reading) => reading.hint.as_deref(),
            Self::Checks(_) | Self::Xyz(_) | Self::Tool { .. } => None,
        }
    }
}

impl FieldVm {
    /// A row holding `kind`, or where `read_only` its value as a reading (`Xyz` for axes) in place
    /// of its control: a model that comes with the app is shown, not refused. None for a value
    /// shown only that is empty.
    pub(crate) fn of(kind: FieldKindVm, read_only: bool) -> Option<Self> {
        match read_only {
            true => kind.shown_only().map(Self::new),
            false => Some(Self::new(kind)),
        }
    }
}

impl FieldKindVm {
    /// Its value as a reading in place of its control; None where there is no value to show.
    fn shown_only(self) -> Option<Self> {
        use crate::format::measurement;
        let reading = |label: String, value: String, unit: Option<String>| {
            Some(Self::Reading(super::ReadingVm::new(label, value, unit.unwrap_or_default())))
        };
        match self {
            Self::Text(field) | Self::TextArea { field, .. } if field.value.is_empty() => None,
            Self::Text(field) | Self::TextArea { field, .. } => reading(field.label, field.value, None),
            Self::Number(field) => reading(field.label, measurement(field.value?), field.unit),
            Self::Select(select) => {
                let chosen = select.chosen()?.label().to_owned();
                reading(select.label, chosen, None)
            }
            Self::Checks(checks) => {
                let on: Vec<&str> = checks
                    .items
                    .iter()
                    .filter(|item| item.on == Some(true))
                    .map(|item| item.label.as_str())
                    .collect();
                let value = (!on.is_empty()).then(|| on.join(", "))?;
                reading(checks.label.to_owned(), value, None)
            }
            Self::Axes(axes) => {
                let values: Vec<f64> = axes.fields.iter().filter_map(|field| field.value).collect();
                let value = match values.as_slice() {
                    [x, y, z] => XyzVm::of([*x, *y, *z]),
                    [x, y] => XyzVm::xy([*x, *y]),
                    _ => return None,
                };
                let unit = axes.fields.first().and_then(|field| field.unit.clone());
                Some(Self::Xyz(XyzRowVm { label: axes.label, value, unit }))
            }
            kind => Some(kind),
        }
    }
}

/// A group of field rows under its legend, led by its icon and explained by its
/// hint, with icon buttons at the legend's end (Add); a group without a legend has none (a
/// panel's first). A panel, a card's body or a dialog's form is a list of these, drawn by
/// `widgets::field_group`: groups `GROUP_GAP` apart, rows `FIELD_GAP` apart.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldGroupVm {
    pub legend: Option<String>,
    pub icon: Option<IconId>,
    pub hint: Option<String>,
    pub actions: Vec<super::ActionVm>,
    pub fields: Vec<FieldVm>,
}

impl FieldGroupVm {
    /// `fields` without a legend.
    pub fn new(fields: Vec<FieldVm>) -> Self {
        Self { legend: None, icon: None, hint: None, actions: Vec::new(), fields }
    }

    /// `fields` under `legend`.
    pub fn titled(legend: impl Into<String>, fields: Vec<FieldVm>) -> Self {
        Self { legend: Some(legend.into()), ..Self::new(fields) }
    }

    /// The same group, its legend led by `icon`.
    pub fn with_icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The same group, its legend explained by `hint`.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same group, `action` at its legend's end.
    pub fn with_action(mut self, action: super::ActionVm) -> Self {
        self.actions.push(action);
        self
    }
}
