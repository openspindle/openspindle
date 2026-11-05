//! The view models: plain data the UI draws. Every control carries the command it emits and
//! whether it is available; nothing here knows egui.
//!
//! This module holds what the whole window shares: the app's view, the pages and the dialog
//! host's enum, and the building blocks every area uses (actions, readings, badges, alerts,
//! empty states, progress, toggle groups). Each area's own view models are in the file named as
//! its presenter file (`vm/device_jog.rs` beside `presenter/device_jog.rs`), owned with it.

use openspindle_app::Command;

use crate::presenter::reason_words::reason_text;
use openspindle_ports::Finish;

use crate::icon::IconId;

mod agents;
mod anchors;
mod approvals;
mod arrange;
mod camera;
mod configuration;
mod connect;
mod design;
mod design_rules;
mod device_accessories;
mod device_card;
mod device_coordinates;
mod device_header;
mod device_jog;
mod device_overrides;
mod device_spindle;
mod device_status;
mod device_tool;
mod diagnosis;
mod field;
mod flow;
mod fusion;
mod glossary;
mod height_map;
mod home;
mod import;
mod inspector_operation;
mod inspector_setup;
mod inspector_tools;
mod install;
mod item;
mod job_checklist;
mod job_console;
mod job_details;
mod job_listing;
mod job_overlays;
mod job_prompts;
mod job_stages;
mod job_timeline;
mod job_toolbar;
mod materials;
mod menu;
mod model_card;
mod model_panel;
mod models;
mod notices;
mod pcb;
mod point_panel;
mod prepare_toolbar;
mod prepare_tree;
mod selection;
mod settings;
mod simulator;
mod strategy_picture;
mod table;
mod tool_library;
mod tree_node;
mod viewport;
mod visibility;
mod window;

pub use agents::*;
pub use anchors::*;
pub use approvals::*;
pub use arrange::*;
pub use camera::*;
pub use configuration::*;
pub use connect::*;
pub use design::*;
pub use design_rules::*;
pub use device_accessories::*;
pub use device_card::*;
pub use device_coordinates::*;
pub use device_header::*;
pub use device_jog::*;
pub use device_overrides::*;
pub use device_spindle::*;
pub use device_status::*;
pub use device_tool::*;
pub use diagnosis::*;
pub use field::*;
pub use flow::*;
pub use fusion::*;
pub use glossary::*;
pub use height_map::*;
pub use home::*;
pub use import::*;
pub use inspector_operation::*;
pub use inspector_setup::*;
pub use inspector_tools::*;
pub use install::*;
pub use item::*;
pub use job_checklist::*;
pub use job_console::*;
pub use job_details::*;
pub use job_listing::*;
pub use job_overlays::*;
pub use job_prompts::*;
pub use job_stages::*;
pub use job_timeline::*;
pub use job_toolbar::*;
pub use materials::*;
pub use menu::*;
pub use model_card::*;
pub use model_panel::*;
pub use models::*;
pub use notices::*;
pub use pcb::*;
pub use point_panel::*;
pub use prepare_toolbar::*;
pub use prepare_tree::*;
pub use selection::*;
pub use settings::*;
pub use simulator::*;
pub use strategy_picture::*;
pub use table::*;
pub use tool_library::*;
pub use tree_node::*;
pub use viewport::*;
pub use visibility::*;
pub use window::*;

pub(crate) use device_overrides::OverrideKind;
pub(crate) use viewport::fit;

// ---------------------------------------------------------------------------------------------
// Building blocks

/// A control that emits a command: its label, the command and whether it may be used now.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionVm {
    pub(crate) label: String,
    pub(crate) command: Command,
    /// Disabled when not allowed; the reason is shown as the control's tooltip.
    pub(crate) availability: Availability,
    /// The icon drawn before its label, where the control had one.
    pub(crate) icon: Option<IconId>,
    /// What it does, shown as its tooltip while it is available (an icon-only control shows its
    /// label when there is none). Unavailable, the reason shows instead.
    pub(crate) tooltip: Option<String>,
    /// What a click emits after `command`, in order (open a dialog, then read into it).
    pub(crate) then: Vec<Command>,
    /// Whether what it asks for is under way (its availability says so), or it is on.
    pub(crate) state: ActionState,
}

/// What a control is doing besides being available or not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActionState {
    #[default]
    Idle,
    /// What it asks for is under way: a spinner leads it, and it is disabled until that ends.
    Pending,
    /// On: a tool or mode that is active, drawn pressed.
    Pressed,
}

impl ActionVm {
    pub(crate) fn new(label: impl Into<String>, command: Command, availability: Availability) -> Self {
        Self {
            label: label.into(),
            command,
            availability,
            icon: None,
            tooltip: None,
            then: Vec::new(),
            state: ActionState::Idle,
        }
    }

    /// What it says: a button's text, an icon-only control's name.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// What a click emits first.
    pub fn command(&self) -> &Command {
        &self.command
    }

    /// Whether it is allowed, and why not.
    pub fn availability(&self) -> &Availability {
        &self.availability
    }

    /// The icon drawn before its label, if any.
    pub fn icon(&self) -> Option<IconId> {
        self.icon
    }

    /// What it does, while it is available; see `tip`.
    pub fn tooltip(&self) -> Option<&str> {
        self.tooltip.as_deref()
    }

    /// Whether it can be used now: allowed, and not waiting for an answer.
    pub fn enabled(&self) -> bool {
        self.availability.allowed && !self.pending()
    }

    /// Why it is disabled, if it is ("Unavailable." when the decision gave no reason).
    pub fn reason(&self) -> Option<&str> {
        reason_of(&self.availability)
    }

    /// Its tooltip: the reason while it is unavailable, else what it does.
    pub fn tip(&self) -> Option<&str> {
        self.reason().or(self.tooltip.as_deref())
    }

    /// An icon-only control's tooltip: the reason, what it does, or its label.
    pub fn icon_tip(&self) -> &str {
        self.tip().unwrap_or(&self.label)
    }

    /// Every command a click emits, in order.
    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        std::iter::once(&self.command).chain(&self.then)
    }

    /// Whether what it asks for is under way: as its availability says, or as it was marked.
    pub fn pending(&self) -> bool {
        self.availability.pending || self.state == ActionState::Pending
    }

    pub fn pressed(&self) -> bool {
        self.state == ActionState::Pressed
    }

    /// The same control with `icon` before its label.
    pub(crate) fn with_icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The same control, explained by `tooltip` while it is available.
    pub(crate) fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// The same control, emitting `then` after its command.
    pub(crate) fn then(mut self, then: Command) -> Self {
        self.then.push(then);
        self
    }

    /// The same control, drawn pressed while `pressed`.
    pub(crate) fn with_pressed(mut self, pressed: bool) -> Self {
        if pressed {
            self.state = ActionState::Pressed;
        }
        self
    }

    /// The same control, refused for `reason` when there is one.
    pub(crate) fn refused_for(mut self, reason: Option<impl Into<String>>) -> Self {
        if let Some(reason) = reason {
            self.availability = Availability::unavailable(reason);
        }
        self
    }
}

/// What a control's availability is: allowed, or refused with its reason worded. View models
/// carry it, and widgets draw it; nothing in the UI decides one.
#[derive(Debug, Clone, PartialEq)]
pub struct Availability {
    pub allowed: bool,
    /// Allowed, but it waits until the running job ends.
    pub deferred: bool,
    /// Refused because what it asks for is under way now: its control shows that it is.
    pub pending: bool,
    pub reason: Option<String>,
}

impl Availability {
    pub fn allowed() -> Self {
        Self { allowed: true, deferred: false, pending: false, reason: None }
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self { allowed: false, deferred: false, pending: false, reason: Some(reason.into()) }
    }

    /// Refused while what it asks for is under way, `doing` saying what that is.
    pub fn pending(doing: impl Into<String>) -> Self {
        Self { allowed: false, deferred: false, pending: true, reason: Some(doing.into()) }
    }
}

/// The app's decision, its reason worded.
impl From<&openspindle_app::Availability> for Availability {
    fn from(decided: &openspindle_app::Availability) -> Self {
        let reason = decided.reason.as_ref().map(reason_text);
        Self { allowed: decided.allowed, deferred: decided.deferred, pending: decided.pending, reason }
    }
}

impl From<openspindle_app::Availability> for Availability {
    fn from(decided: openspindle_app::Availability) -> Self {
        Self::from(&decided)
    }
}

/// What a disabled control without a reason says.
pub const UNAVAILABLE: &str = "Unavailable.";

/// Why `availability` refuses, if it does ("Unavailable." when the decision gave no reason).
pub fn reason_of(availability: &Availability) -> Option<&str> {
    match (availability.allowed, availability.reason.as_deref()) {
        (true, _) => None,
        (false, Some(reason)) => Some(reason),
        (false, None) => Some(UNAVAILABLE),
    }
}

/// How a badge or status is coloured, as the badge variants are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Default,
    Secondary,
    Outline,
    Destructive,
    Warning,
}

/// A label with its reading, as a status row shows it ("Feed Rate", "1,200", "mm/min"), a fact
/// ("Range", "0.21 mm") or a row of a card ("T", "0.000", led by nothing; "", "12,000" led by
/// the spindle's icon).
#[derive(Clone, Debug, PartialEq)]
pub struct ReadingVm {
    /// Empty for a reading its lead names.
    pub label: String,
    pub value: String,
    /// Shown after the value; empty for none.
    pub unit: String,
    /// The label's tooltip; the whole reading's without a label.
    pub hint: Option<String>,
    /// What stands before the label (or the value, without one).
    pub lead: Option<ReadingLead>,
    /// A text value (a name, a link, a description), cut short where its row has no room for it;
    /// false for a number, which is drawn whole and its label gives way.
    pub text: bool,
}

impl ReadingVm {
    pub fn new(label: impl Into<String>, value: impl Into<String>, unit: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            unit: unit.into(),
            hint: None,
            lead: None,
            text: false,
        }
    }

    /// A reading of a text value (`text`), without a unit.
    pub fn text(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { text: true, ..Self::new(label, value, "") }
    }

    /// The same, explained by `hint`.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same, led by `lead`.
    pub fn with_lead(mut self, lead: ReadingLead) -> Self {
        self.lead = Some(lead);
        self
    }
}

/// What leads a reading: an icon (`size={14}`, muted), or an axis' letter in its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingLead {
    Icon(IconId),
    Axis(openspindle_ports::Axis),
}

/// A switch: its state and the command that flips it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToggleVm {
    pub label: String,
    /// None while unknown.
    pub on: Option<bool>,
    /// What flipping it emits.
    pub action: ActionVm,
    /// What it means, shown on its label.
    pub hint: Option<String>,
}

impl ToggleVm {
    /// The same switch, explained by `hint` on its label.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// How serious a finding is: what an alert, a notice, a diagnostic or a check says it is, in
/// order of seriousness (`max` is the worst).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Something done as asked (a notice's `toast.success`).
    Success,
    #[default]
    Info,
    Warning,
    Error,
}

impl Severity {
    /// Its icon: an error's circle, a warning's triangle, information's circle, success's check.
    pub fn icon(self) -> IconId {
        match self {
            Self::Error => IconId::CircleAlert,
            Self::Warning => IconId::TriangleAlert,
            Self::Info => IconId::Info,
            Self::Success => IconId::CircleCheck,
        }
    }

    /// Its icon in a notice: an error's octagon, else [`Self::icon`].
    pub fn notice_icon(self) -> IconId {
        match self {
            Self::Error => IconId::OctagonX,
            other => other.icon(),
        }
    }

    /// Its name, as an icon's tooltip says it: "Error", "Warning".
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Info => "Info",
            Self::Success => "Success",
        }
    }

    /// The alert variant it is shown in.
    pub fn alert(self) -> AlertVariantVm {
        match self {
            Self::Error => AlertVariantVm::Destructive,
            Self::Warning => AlertVariantVm::Warning,
            Self::Info | Self::Success => AlertVariantVm::Default,
        }
    }

    /// The badge tone it is counted in.
    pub fn tone(self) -> Tone {
        match self {
            Self::Error => Tone::Destructive,
            Self::Warning => Tone::Warning,
            Self::Info | Self::Success => Tone::Secondary,
        }
    }
}

impl From<openspindle_ports::DiagnosticLevel> for Severity {
    fn from(level: openspindle_ports::DiagnosticLevel) -> Self {
        match level {
            openspindle_ports::DiagnosticLevel::Error => Self::Error,
            openspindle_ports::DiagnosticLevel::Warning => Self::Warning,
        }
    }
}

impl From<openspindle_app::NoticeLevel> for Severity {
    fn from(level: openspindle_app::NoticeLevel) -> Self {
        match level {
            openspindle_app::NoticeLevel::Error => Self::Error,
            openspindle_app::NoticeLevel::Warning => Self::Warning,
            openspindle_app::NoticeLevel::Info => Self::Info,
            openspindle_app::NoticeLevel::Success => Self::Success,
        }
    }
}

/// A badge or a count (`Badge`): what leads its label, its label, its tone and its tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct BadgeVm {
    pub label: String,
    pub tone: Tone,
    /// What it means, shown while it is hovered: "3 fixtures".
    pub tooltip: Option<String>,
    /// Before its label: an icon, or a spinner while what it says is under way ("Running · 42%").
    pub lead: Option<BadgeLeadVm>,
}

/// What leads a badge's label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BadgeLeadVm {
    Icon(IconId),
    /// What it says is under way.
    Spinner,
}

impl BadgeVm {
    pub fn new(label: impl Into<String>, tone: Tone) -> Self {
        Self { label: label.into(), tone, tooltip: None, lead: None }
    }

    /// The same badge, explained by `tooltip`.
    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// The same badge, its label led by `lead`.
    pub fn with_lead(mut self, lead: BadgeLeadVm) -> Self {
        self.lead = Some(lead);
        self
    }

    /// A count ("3", secondary), said in words in its tooltip ("3 fixtures", "1 fixture").
    pub fn count(n: usize, one: &str, many: &str) -> Self {
        Self::new(n.to_string(), Tone::Secondary).with_tooltip(crate::format::count(n, one, many))
    }
}

/// A labelled select whose options are actions (`Field` with an `OptionSelect`): its label,
/// explained by `hint`, and the option chosen, by its place. Each option emits its own commands
/// and carries its icon; an unavailable one stays listed, disabled with its reason. The select is
/// disabled while no option is available. Options may be grouped under headings, the clearing ✕
/// sits in the trigger while an option is chosen, and an action may close the list ("Edit
/// Materials…").
#[derive(Clone, Debug, PartialEq)]
pub struct SelectFieldVm {
    pub label: String,
    pub hint: Option<String>,
    pub options: Vec<ActionVm>,
    /// The option shown; None shows the placeholder.
    pub selected: Option<usize>,
    /// What it shows, muted, while no option is chosen: "Select Material".
    pub placeholder: Option<String>,
    /// For a select of materials, each option's material in the options' order, its swatch
    /// before the option's label (and the chosen one's in the trigger). Empty otherwise: an
    /// option is led by its icon.
    pub swatches: Vec<Finish>,
    /// The headings over runs of options ("This Model", "Materials Library"), in order; empty
    /// for a select whose options are not grouped.
    pub groups: Vec<SelectGroupVm>,
    /// The trigger's ✕, while an option is chosen and the choice may be cleared.
    pub clear: Option<ActionVm>,
    /// The entry after the options, past a separator ("Edit Materials…").
    pub footer: Option<ActionVm>,
}

/// A heading over a run of a select's options.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectGroupVm {
    pub label: String,
    /// The places of the options under it.
    pub options: std::ops::Range<usize>,
}

impl SelectFieldVm {
    /// `options` labelled `label`, showing the one at `selected`.
    pub fn new(label: impl Into<String>, options: Vec<ActionVm>, selected: Option<usize>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            options,
            selected,
            placeholder: None,
            swatches: Vec::new(),
            groups: Vec::new(),
            clear: None,
            footer: None,
        }
    }

    /// The swatch of the option at `index`, for a select of materials.
    pub fn swatch(&self, index: usize) -> Option<&Finish> {
        self.swatches.get(index)
    }

    /// `options` labelled `label`, each marked whether it is the one chosen: shows the first so
    /// marked.
    pub fn marked(label: impl Into<String>, options: Vec<(bool, ActionVm)>) -> Self {
        let selected = options.iter().position(|(chosen, _)| *chosen);
        Self::new(label, options.into_iter().map(|(_, option)| option).collect(), selected)
    }

    /// The same select, showing `placeholder` while no option is chosen.
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// The same select, explained by `hint` on its label.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same select, disabled as a whole for `reason` when there is one (`OptionSelect
    /// disabled`): every option refused for it.
    pub fn refused_for(mut self, reason: Option<&str>) -> Self {
        if let Some(reason) = reason {
            for option in &mut self.options {
                option.availability = Availability::unavailable(reason);
            }
        }
        self
    }

    /// Whether the select can be opened: while any option can be chosen; refused otherwise, for
    /// the shown option's reason (or the first's).
    pub fn availability(&self) -> Availability {
        if self.options.iter().any(ActionVm::enabled) {
            return Availability::allowed();
        }
        let reason = self.chosen().or(self.options.first()).and_then(ActionVm::reason).unwrap_or(UNAVAILABLE);
        Availability::unavailable(reason)
    }

    /// The option shown.
    pub fn chosen(&self) -> Option<&ActionVm> {
        self.options.get(self.selected?)
    }
}

/// A choice that emits its own command, and whether it is the one chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceActionVm {
    pub selected: bool,
    pub action: ActionVm,
}

/// A row of toggles, one pressed (`ToggleGroup`): each option emits its own command.
#[derive(Clone, Debug, PartialEq)]
pub struct ToggleGroupVm {
    pub options: Vec<ChoiceActionVm>,
}

impl ToggleGroupVm {
    /// `options`, each marked whether it is the one chosen.
    pub fn marked(options: Vec<(bool, ActionVm)>) -> Self {
        let options = options.into_iter().map(|(selected, action)| ChoiceActionVm { selected, action });
        Self { options: options.collect() }
    }
}

/// How an alert is coloured (`Alert`'s variants).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertVariantVm {
    #[default]
    Default,
    Destructive,
    Warning,
}

/// An alert (`Alert`): its icon (a spinner while `pending`), title and description, the
/// paragraphs and the bulleted lines under them, the action at its top right (`AlertAction`) and
/// the buttons under its text. Its buttons take the alert's variant.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertVm {
    pub variant: AlertVariantVm,
    pub icon: Option<IconId>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// At its top right: one action on what it reports (Retry, Fix).
    pub action: Option<ActionVm>,
    /// Paragraphs after the description: what it means, then what to do.
    pub body: Vec<String>,
    /// Lines after the paragraphs, bulleted: the files that could not be read.
    pub bullets: Vec<String>,
    /// Under its text, in order: what resolves it (Unlock, Reset, Read Switches).
    pub actions: Vec<ActionVm>,
    /// What it reports is under way: a spinner in place of its icon.
    pub pending: bool,
}

impl AlertVm {
    /// An alert in `severity`'s variant, led by its icon.
    pub fn of(severity: Severity, title: Option<String>, description: Option<String>) -> Self {
        Self { variant: severity.alert(), icon: Some(severity.icon()), title, description, ..Self::default() }
    }

    /// The same alert, `action` at its top right.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.action = Some(action);
        self
    }

    /// The same alert, `body` after its description.
    pub fn with_body(mut self, body: Vec<String>) -> Self {
        self.body = body;
        self
    }

    /// The same alert, `bullets` after its paragraphs.
    pub fn with_bullets(mut self, bullets: Vec<String>) -> Self {
        self.bullets = bullets;
        self
    }

    /// The same alert, `actions` under its text.
    pub fn with_actions(mut self, actions: Vec<ActionVm>) -> Self {
        self.actions = actions;
        self
    }

    /// The same alert, a spinner in place of its icon while `pending`.
    pub fn with_pending(mut self, pending: bool) -> Self {
        self.pending = pending;
        self
    }
}

/// An empty state (`Empty`): its icon, title, description and actions, in its look.
#[derive(Clone, Debug, PartialEq)]
pub struct EmptyVm {
    pub icon: Option<IconId>,
    pub title: String,
    pub description: Option<String>,
    /// Under its text, in order (Open Project, Add Models).
    pub actions: Vec<ActionVm>,
    pub look: EmptyLook,
}

/// Where an empty state stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EmptyLook {
    /// Centred in the place it fills (a dialog's body, a panel).
    #[default]
    Plain,
    /// Centred in a bordered frame, where a section's tiles would be (Home's sections).
    Outlined,
    /// A muted line where a list's rows would be.
    Inline,
}

impl EmptyVm {
    /// An empty state that only says `title`.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            description: None,
            actions: Vec::new(),
            look: EmptyLook::Plain,
        }
    }

    /// The same, `action` under its text after the ones it has.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.actions.push(action);
        self
    }

    /// The same, in `look`.
    pub fn with_look(mut self, look: EmptyLook) -> Self {
        self.look = look;
        self
    }

    /// The same, led by `icon` (`EmptyMedia variant="icon"`).
    pub fn with_icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The same, `description` under its title.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Work under way, as the place its result will show says it: "Reading NC programs…". Drawn
/// with a spinner: filling its place while the place waits for it (a dialog's body, a panel, the
/// page), or in a line beside what stays usable meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadingVm {
    pub label: String,
    /// What it fills while it fills a place.
    pub fill: LoadingFill,
}

/// What a loading view fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LoadingFill {
    /// The place its result will show, centred in it.
    #[default]
    Place,
    /// The page, a third of the way down (a project being opened).
    Page,
}

impl LoadingVm {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), fill: LoadingFill::Place }
    }
}

/// What stands after a header's title, or as a line of its own: a count or a state as a badge,
/// work under way, or a line led by its icon ("Command confirmed").
#[derive(Clone, Debug, PartialEq)]
pub enum StatusVm {
    Badge(BadgeVm),
    /// A spinner and what is under way: "Homing…".
    Loading(LoadingVm),
    Line(StatusLineVm),
}

/// A status line (`widgets::status_text`): its text in its severity's colour (an error's, a
/// warning's, muted for information and success), led by its icon when it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusLineVm {
    pub severity: Severity,
    pub text: String,
    pub icon: Option<IconId>,
}

impl StatusLineVm {
    /// `text` in `severity`'s colour, without an icon.
    pub fn new(severity: Severity, text: impl Into<String>) -> Self {
        Self { severity, text: text.into(), icon: None }
    }

    /// `text` in `severity`'s colour, led by its icon.
    pub fn led(severity: Severity, text: impl Into<String>) -> Self {
        Self { icon: Some(severity.icon()), ..Self::new(severity, text) }
    }
}

/// A finding on a line of its own (`widgets::issue_line`): led by its severity's icon (its
/// [`Severity::label`] the tooltip), the program line it is about, what is wrong (its
/// suggestion is that line's tooltip) and the buttons that resolve it.
#[derive(Clone, Debug, PartialEq)]
pub struct IssueVm {
    pub severity: Severity,
    pub line: Option<IssueLineVm>,
    /// What is wrong, a sentence.
    pub problem: String,
    /// What to do about it, a sentence.
    pub suggestion: Option<String>,
    pub actions: Vec<ActionVm>,
}

/// The program line an issue is about.
#[derive(Clone, Debug, PartialEq)]
pub struct IssueLineVm {
    /// 1-based.
    pub line: u32,
    /// "Line 12".
    pub label: String,
}

impl IssueVm {
    /// `problem`, in `severity`, with nothing more.
    pub fn new(severity: Severity, problem: impl Into<String>) -> Self {
        Self { severity, line: None, problem: problem.into(), suggestion: None, actions: Vec::new() }
    }

    /// The same issue, about program line `line`.
    pub fn on_line(mut self, line: u32) -> Self {
        self.line = Some(IssueLineVm { line, label: format!("Line {line}") });
        self
    }

    /// The same issue, `suggestion` after its problem.
    pub fn with_suggestion(mut self, suggestion: Option<String>) -> Self {
        self.suggestion = suggestion;
        self
    }

    /// The same issue, resolved by `action` after the ones it has.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.actions.push(action);
        self
    }
}

/// A run of a sentence (`widgets::rich_text`): plain text, text in the medium weight, a value with its
/// digits in the numeric face, or an axis letter in its colour with a value in the numeric face
/// (`AxisValue`), after a space or `joined` to it as in Z0.
#[derive(Clone, Debug, PartialEq)]
pub enum TextRun {
    Text(String),
    Medium(String),
    Numeric(String),
    Axis { axis: openspindle_ports::Axis, value: String, joined: bool },
}

/// What a place shows of what comes in the background: the work under way, why it failed, or
/// what came.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadVm<T> {
    Loading(LoadingVm),
    /// Why it could not be had: a destructive alert in its place.
    Failed(Box<AlertVm>),
    Ready(T),
}

impl<T> LoadVm<T> {
    /// Failed for `reason`.
    pub fn failed(reason: impl Into<String>) -> Self {
        Self::Failed(Box::new(AlertVm::of(Severity::Error, Some(reason.into()), None)))
    }

    /// `loading` while it is under way, else `failed` when it failed, else `ready`.
    pub fn of(loading: Option<LoadingVm>, failed: Option<&str>, ready: impl FnOnce() -> T) -> Self {
        match (loading, failed) {
            (Some(loading), _) => Self::Loading(loading),
            (None, Some(reason)) => Self::failed(reason),
            (None, None) => Self::Ready(ready()),
        }
    }

    /// What came, once it has.
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// A progress bar with its label and value (`Progress` with `ProgressLabel`, `ProgressValue`;
/// a bar shown alone is named by its label, as `aria-label`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressVm {
    /// "Current Program", "Transfer Progress".
    pub label: String,
    /// "42%", "Line 120 of 5,310".
    pub value: String,
    /// 0–1.
    pub fraction: f32,
    /// Under the bar at its start and at its end: "Line 101 of 136", "3 min 37 s".
    pub start: Option<ReadingVm>,
    pub end: Option<ReadingVm>,
}

impl ProgressVm {
    /// A bar `percent` (0–100) done, its value that percent ("42%").
    pub fn percent(label: impl Into<String>, percent: f64) -> Self {
        Self {
            label: label.into(),
            value: crate::format::percent_text(Some(percent)),
            fraction: (percent / 100.0).clamp(0.0, 1.0) as f32,
            start: None,
            end: None,
        }
    }

    /// The same bar, `start` and `end` under it.
    pub fn with_ends(mut self, start: Option<ReadingVm>, end: Option<ReadingVm>) -> Self {
        self.start = start;
        self.end = end;
        self
    }
}

/// A job's status as a badge shows it (`jobStatus`).
#[derive(Clone, Debug, PartialEq)]
pub struct JobStatusVm {
    /// "Running · 42%", "Install T3", "Completed", …
    pub label: String,
    pub tone: Tone,
    /// Shows a spinner (transferring, running, finishing).
    pub busy: bool,
    /// The icon inside the badge once the job waits or has ended; None
    /// while busy, which shows the spinner instead.
    pub icon: Option<IconId>,
}

// ---------------------------------------------------------------------------------------------
// App

/// Everything the UI draws this frame.
#[derive(Clone, Debug)]
pub struct AppView {
    pub shell: ShellVm,
    pub page: PageVm,
    pub dialog: Option<DialogVm>,
    pub notices: Vec<NoticeVm>,
    /// The soonest a shown text changes with time alone (an approval's age): the UI repaints
    /// then (`ctx.request_repaint_after`). None when nothing on show ticks.
    pub repaint_after: Option<std::time::Duration>,
}

/// The header and what the whole window shares.
#[derive(Clone, Debug)]
pub struct ShellVm {
    /// The project's name, with the file's.
    pub title: String,
    /// Unsaved changes.
    pub dirty: bool,
    /// Goes up each time the app asks for the user's attention (a send from Autodesk Fusion).
    pub attention: u64,
    /// Whether the app approved closing the window (Quit, after any unsaved changes or a running
    /// job were asked about): the window closes.
    pub close_approved: bool,
    pub tabs: Vec<TabVm>,
    /// The job's badge, shown while a job exists and the Job tab is not open.
    pub job: Option<JobIndicatorVm>,
    pub theme: openspindle_ports::ThemeMode,
    /// The panels' widths, points.
    pub panel_widths: openspindle_ports::PanelWidths,
    /// The menus, from the command catalog.
    pub menus: Vec<MenuVm>,
    /// Stop, in the header on every page; enabled as the snapshot allows it.
    pub stop: ActionVm,
    /// The AI agents button, before the approvals badge; whether agents are on.
    pub agents: ActionVm,
    /// Requests from other clients waiting for the user's approval.
    pub approvals: ApprovalsVm,
    /// What files dragged over the window are told, and what dropping them emits.
    pub drop: DropVm,
}

impl ShellVm {
    /// That the system's appearance is dark (or light) now, for Color mode System.
    pub fn system_theme(&self, dark: bool) -> Command {
        Command::Shell(openspindle_app::ShellCmd::SystemTheme(dark))
    }

    /// A close the system asks for (the window's close button, the Dock's Quit), asked of the app
    /// as the Quit menu item asks it.
    pub fn request_close(&self) -> Command {
        Command::Shell(openspindle_app::ShellCmd::RequestClose)
    }
}

/// A page tab: Home, an open document, Job or Device.
#[derive(Clone, Debug, PartialEq)]
pub struct TabVm {
    pub page: openspindle_app::Page,
    pub active: bool,
    /// A job is active: the Job tab shows a red dot ("(running)" for screen readers).
    pub running: bool,
    /// Work on its document under way (the project being saved): a spinner after its label.
    pub busy: Option<LoadingVm>,
    pub action: ActionVm,
    /// A document's close button.
    pub close: Option<ActionVm>,
}

/// The job's status badge in the header.
#[derive(Clone, Debug, PartialEq)]
pub struct JobIndicatorVm {
    pub status: JobStatusVm,
    /// "Open the Job Tab".
    pub title: &'static str,
    pub action: ActionVm,
}

/// A menu of the menu bar.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuVm {
    pub title: &'static str,
    pub entries: Vec<MenuEntryVm>,
}

// ---------------------------------------------------------------------------------------------
// Pages

/// The page on show.
#[derive(Clone, Debug)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum PageVm {
    Home(HomeVm),
    Prepare(PrepareVm),
    /// A document in Design mode: a fixture's model.
    Design(DesignVm),
    Job(JobVm),
    Device(DeviceVm),
    /// What the page waits for: a project being opened, in place of Home or the project.
    Loading(LoadingVm),
}

/// Prepare: the sidebar, the 3D view, and what is drawn over it.
#[derive(Clone, Debug)]
pub struct PrepareVm {
    pub sidebar: SidebarVm,
    pub viewport: ViewportVm,
    /// The tools that act on the 3D view's selection.
    pub toolbar: PrepareToolbarVm,
    /// Arrange mode's hint and menu.
    pub arrange: ArrangeVm,
    /// The interactive flow's bar and step panel, while one is on.
    pub flow: Option<FlowVm>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SidebarVm {
    /// The setups' tree, each setup's Coordinates (live as the machine moves) after its
    /// operations, and its selection bar.
    pub tree: SetupTreeVm,
    pub inspector: InspectorVm,
}

/// Job: the details at the left, the 3D view, the program at the right.
#[derive(Clone, Debug)]
pub struct JobVm {
    pub details: JobDetailsVm,
    pub viewport: ViewportVm,
    /// The machine's status and origin over the 3D view.
    pub overlays: JobOverlaysVm,
    /// The camera's picture-in-picture over the 3D view.
    pub camera: JobCameraVm,
    /// The timeline under the 3D view.
    pub timeline: TimelineVm,
    pub program: ProgramVm,
}

/// The right column: the G-code listing and the console.
#[derive(Clone, Debug)]
pub struct ProgramVm {
    /// The G-code listing over the console.
    pub listing: ListingVm,
    pub console: ConsoleVm,
}

/// Device: the header, then the cards.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceVm {
    pub header: DeviceHeaderVm,
    pub status: DeviceStatusVm,
    pub coordinates: CoordinatesVm,
    pub jog: JogVm,
    pub spindle: SpindleVm,
    pub overrides: OverridesVm,
    pub accessories: AccessoriesVm,
    pub tool: DeviceToolVm,
    pub camera: DeviceCameraVm,
    pub diagnosis: DiagnosisVm,
    pub anchors: AnchorsVm,
    pub height_map: HeightMapVm,
    pub configuration: ConfigurationVm,
    pub simulator: SimulatorVm,
}

// ---------------------------------------------------------------------------------------------
// Dialogs

/// The dialog on show: one variant per dialog, each drawn by its own file in the UI.
#[derive(Clone, Debug, PartialEq)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum DialogVm {
    Settings(SettingsVm),
    ToolLibrary(ToolLibraryVm),
    Materials(Box<MaterialsDialogVm>),
    Connect(ConnectVm),
    /// A question with its answers: saving before something replaces the project, leaving a
    /// running job, quitting while one runs, zeroing, resetting the machine.
    Confirm(ConfirmVm),
    SetWorkOffset(SetWorkOffsetVm),
    HeightMap(HeightMapDialogVm),
    Configuration(ConfigurationDialogVm),
    SaveAsAnchor(SaveAsAnchorVm),
    /// "Write the anchors to the device?" with what changes.
    WriteAnchors(WriteAnchorsVm),
    Models(ModelsVm),
    AddOperation(AddOperationVm),
    Probing(ProbingVm),
    NcSource(NcSourceVm),
    Import(ImportVm),
    Fusion(FusionVm),
    Pcb(PcbVm),
    PcbTool(PcbToolVm),
    WorkspaceSettings(WorkspaceSettingsVm),
    DesignRules(DesignRulesVm),
    ErrorReport(ErrorReportVm),
    LoadIssues(LoadIssuesVm),
    Glossary(GlossaryVm),
    Licenses(LicensesVm),
    Agents(AgentsVm),
    /// "Change Tool" while the machine waits for a manual tool change, when no other dialog is
    /// open (it waits for that one to close).
    ToolChange(ToolChangeDialogVm),
}

impl DialogVm {
    /// What closing it without an answer emits (Escape, a click outside, its close button): its
    /// close or cancelling button. None for one that decides itself (Configuration asks whether
    /// to discard its edits first).
    pub fn dismiss(&self) -> Option<&ActionVm> {
        match self {
            Self::Settings(vm) => Some(&vm.close),
            Self::ToolLibrary(vm) => Some(&vm.close),
            Self::Materials(vm) => Some(&vm.close),
            Self::Connect(vm) => Some(&vm.close),
            Self::Confirm(vm) => vm.actions.first(),
            Self::SetWorkOffset(vm) => Some(&vm.cancel),
            Self::HeightMap(vm) => Some(&vm.close),
            Self::Configuration(_) => None,
            Self::SaveAsAnchor(vm) => Some(&vm.cancel),
            Self::WriteAnchors(vm) => Some(&vm.cancel),
            Self::Models(vm) => Some(&vm.close),
            Self::AddOperation(vm) => Some(&vm.close),
            Self::Probing(vm) => Some(&vm.close),
            Self::NcSource(vm) => Some(&vm.close),
            Self::Import(vm) => Some(&vm.close),
            Self::Fusion(vm) => Some(&vm.close),
            Self::Pcb(vm) => Some(&vm.close),
            Self::PcbTool(vm) => Some(&vm.cancel),
            Self::WorkspaceSettings(vm) => Some(&vm.close),
            Self::DesignRules(vm) => Some(&vm.close),
            Self::ErrorReport(vm) => Some(&vm.close),
            Self::LoadIssues(vm) => Some(&vm.close),
            Self::Glossary(vm) => Some(&vm.close),
            Self::Licenses(vm) => Some(&vm.close),
            Self::Agents(vm) => Some(&vm.close),
            Self::ToolChange(vm) => Some(&vm.dismiss),
        }
    }

    /// Whether a click outside it closes it: not for a question that came from outside the app,
    /// nor for the machine's tool change, which a click meant for the page must
    /// not dismiss.
    pub fn outside_closes(&self) -> bool {
        match self {
            Self::Confirm(vm) => vm.outside_closes,
            Self::ToolChange(_) => false,
            _ => true,
        }
    }
}

/// The name of a dialog's or card's close button (an icon-only control's name).
pub const CLOSE: &str = "Close";

/// A question with its buttons, the confirming one last.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmVm {
    pub title: String,
    pub body: String,
    pub actions: Vec<ActionVm>,
    /// The confirming button destroys something (Reset, Discard): drawn destructive.
    pub destructive: bool,
    /// A click outside closes it, as its cancelling button would; off for one that came from
    /// outside the app (a send from Autodesk Fusion), which the click that brings the window
    /// forward must not answer.
    pub outside_closes: bool,
}
