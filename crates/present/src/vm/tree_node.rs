//! The trees: the one shape every tree (the setup tree, a model's document's tree) is made of,
//! and `widgets::tree` draws. A tree has its search and its nodes. A node is a group (Setups,
//! Operations, Coordinates: a count, perhaps loading) or an item (a setup, a model, an operation,
//! a toolpath, a path, an Origin, a point: a name, perhaps a value, a count of its errors, a
//! name to rename in place). Both have their eye, their actions (shown at the row's end while it
//! is hovered or selected), their menu (the same actions, said by their verbs) and the nodes
//! they hold. A row's icon, name and form come from what it is, never from its state.

use std::sync::Arc;

use openspindle_app::{Command, DesignItem};
use openspindle_ports::composition::{GeometryRef, MaterialRef, NodePath, NodeRef};
use openspindle_ports::{CoordinateItem, Finish, OperationId, SetupId};

use super::{
    ActionVm, BadgeVm, EmptyVm, IconId, LoadingVm, MenuEntryVm, TextFieldVm, ToggleVm, ToolPictureVm, XyzVm,
};

/// A row's id, unique among the trees on show: what a tree keeps its open state, its reveal and
/// its scroll under. Made by its constructors alone, one for each kind of row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RowId(String);

impl RowId {
    /// The project's row.
    pub fn project() -> Self {
        Self("project".to_owned())
    }

    /// The Setups group.
    pub fn setups() -> Self {
        Self("setups".to_owned())
    }

    /// A setup's row.
    pub fn setup(plate: &SetupId) -> Self {
        Self(format!("setup:{plate}"))
    }

    /// A setup's Models group.
    pub fn models(plate: &SetupId) -> Self {
        Self(format!("models:{plate}"))
    }

    /// A node of a setup's assembly (an occurrence's root or a model it is made of).
    pub fn node(plate: &SetupId, node: &NodeRef) -> Self {
        Self(format!("setup:{plate}:node:{node}"))
    }

    /// The Coordinates of a node of a setup's assembly.
    pub fn node_coordinates(plate: &SetupId, node: &NodeRef) -> Self {
        Self(format!("setup:{plate}:coordinates:{node}"))
    }

    /// A point of a setup's assembly.
    pub fn point(plate: &SetupId, point: &GeometryRef) -> Self {
        Self(format!("setup:{plate}:point:{point}"))
    }

    /// A setup's Operations group.
    pub fn operations(plate: &SetupId) -> Self {
        Self(format!("operations:{plate}"))
    }

    /// An operation.
    pub fn operation(plate: &SetupId, operation: &OperationId) -> Self {
        Self(format!("operation:{plate}:{operation}"))
    }

    /// A group of an operation's toolpaths.
    pub fn group(plate: &SetupId, group: &str) -> Self {
        Self(format!("group:{plate}:{group}"))
    }

    /// A toolpath.
    pub fn section(plate: &SetupId, section: &str) -> Self {
        Self(format!("section:{plate}:{section}"))
    }

    /// An operation's Paths.
    pub fn paths(plate: &SetupId, operation: &OperationId) -> Self {
        Self(format!("paths:{plate}:{operation}"))
    }

    /// The path at `at` of an operation's Paths.
    pub fn path(plate: &SetupId, operation: &OperationId, at: usize) -> Self {
        Self(format!("path:{plate}:{operation}:{at}"))
    }

    /// A setup's Coordinates.
    pub fn coordinates(plate: &SetupId) -> Self {
        Self(format!("coordinates:{plate}"))
    }

    /// The Machine group of a setup's Coordinates.
    pub fn machine_coordinates(plate: &SetupId) -> Self {
        Self(format!("coordinates:{plate}:machine"))
    }

    /// A coordinate of a setup's Coordinates.
    pub fn coordinate(plate: &SetupId, coordinate: &CoordinateItem) -> Self {
        Self(match coordinate {
            CoordinateItem::Machine => format!("coordinates:{plate}:machine:position"),
            CoordinateItem::WorkOffset => format!("coordinates:{plate}:machine:work-offset"),
            CoordinateItem::WorkOrigin => format!("coordinates:{plate}:work-origin"),
            CoordinateItem::Anchor(id) => format!("coordinates:{plate}:machine:anchor:{id}"),
            CoordinateItem::Saved(id) => format!("coordinates:{plate}:{id}"),
        })
    }

    /// A row of a model's document (`document` names it among the documents on show): a model,
    /// its Origin or a point; a face, an edge or a vertex is its model's row.
    pub fn design(document: &str, item: &DesignItem) -> Self {
        Self(match item {
            DesignItem::Model(model) => format!("{document}:model:{model}"),
            DesignItem::Origin(model) => format!("{document}:origin:{model}"),
            DesignItem::Point { holder, id } => format!("{document}:point:{holder}:{id}"),
            DesignItem::Face { node, .. }
            | DesignItem::Edge { node, .. }
            | DesignItem::Vertex { node, .. } => {
                format!("{document}:model:{node}")
            }
        })
    }

    /// The Coordinates of a model of a model's document.
    pub fn design_coordinates(document: &str, model: &NodePath) -> Self {
        Self(format!("{document}:coordinates:{model}"))
    }

    /// A material of the Material editor's tree.
    pub fn material(material: &MaterialRef) -> Self {
        Self(match material {
            MaterialRef::Library(id) => format!("library:{id}"),
            MaterialRef::Model(id) => format!("model:{id}"),
        })
    }

    /// A group of the Material editor's tree: the library's, or the model's own.
    pub fn materials(library: bool) -> Self {
        Self(
            match library {
                true => "materials:library",
                false => "materials:model",
            }
            .to_owned(),
        )
    }

    /// What a tree keys the row by.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A tree: its search over its rows, its nodes, the row to open the way to, and what it shows
/// while the search finds nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeVm {
    /// The search field, sent as it is typed; a short list has none.
    pub search: Option<TextFieldVm>,
    pub nodes: Vec<TreeNodeVm>,
    /// The row selected last (in the tree or the 3D view), to open the way to and show.
    pub reveal: Option<RevealVm>,
    /// "No matches", while a search shows no row.
    pub empty: Option<EmptyVm>,
}

impl TreeVm {
    /// `nodes` under `search`: the deepest row selected is revealed, and "No matches" shows
    /// while a search shows none of them.
    pub fn new(search: TextFieldVm, nodes: Vec<TreeNodeVm>) -> Self {
        let reveal = nodes.iter().find_map(TreeNodeVm::reveal);
        let searching = !search.value.trim().is_empty();
        let empty = (searching && !nodes.iter().any(TreeNodeVm::shown))
            .then(|| EmptyVm::new("No matches").with_look(super::EmptyLook::Inline));
        Self { search: Some(search), nodes, reveal, empty }
    }

    /// `nodes` without a search: a short list in a dialog.
    pub fn without_search(nodes: Vec<TreeNodeVm>) -> Self {
        let reveal = nodes.iter().find_map(TreeNodeVm::reveal);
        Self { search: None, nodes, reveal, empty: None }
    }

    /// Whether a search is under way: every match shows, opened.
    pub fn searching(&self) -> bool {
        self.search.as_ref().is_some_and(|search| !search.value.trim().is_empty())
    }
}

/// A node of a tree. Its group or item is shared, so a tree made again around it (a setup's
/// live Coordinates added to the setups' rows) copies none of it.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeNodeVm {
    Group(Arc<TreeGroupVm>),
    Item(Arc<TreeItemVm>),
}

impl TreeNodeVm {
    pub fn group(group: TreeGroupVm) -> Self {
        Self::Group(Arc::new(group))
    }

    pub fn item(item: TreeItemVm) -> Self {
        Self::Item(Arc::new(item))
    }

    pub fn row(&self) -> &RowId {
        match self {
            Self::Group(group) => &group.row,
            Self::Item(item) => &item.row,
        }
    }

    /// Whether the search shows it.
    pub fn shown(&self) -> bool {
        match self {
            Self::Group(group) => group.shown,
            Self::Item(item) => item.shown,
        }
    }

    pub fn selected(&self) -> bool {
        match self {
            Self::Group(group) => group.selected,
            Self::Item(item) => item.selected,
        }
    }

    pub fn children(&self) -> &[TreeNodeVm] {
        match self {
            Self::Group(group) => &group.children,
            Self::Item(item) => &item.children,
        }
    }

    /// The deepest row selected at or below this node (a toolpath before its operation), and the
    /// rows it lies under, from this node down.
    pub fn reveal(&self) -> Option<RevealVm> {
        if let Some(mut found) = self.children().iter().find_map(TreeNodeVm::reveal) {
            found.ancestors.insert(0, self.row().clone());
            return Some(found);
        }
        self.selected().then(|| RevealVm { row: self.row().clone(), ancestors: Vec::new() })
    }
}

/// A group: its eye, icon and name, its count and what is loading for it, its actions and menu;
/// open by default unless said.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeGroupVm {
    pub row: RowId,
    pub label: String,
    /// Its tooltip: what it is of ("Operations of Setup 1").
    pub title: String,
    pub icon: IconId,
    pub count: Option<BadgeVm>,
    pub eye: Option<EyeVm>,
    /// What is being worked out for it (its setup's toolpaths), shown at its end; its count
    /// stays.
    pub loading: Option<LoadingVm>,
    /// Its actions at its end while it is hovered or selected ("Add Operation to Setup 1").
    pub actions: Vec<TreeActionVm>,
    /// Its row's menu: its actions by their verbs.
    pub menu: Vec<MenuEntryVm>,
    /// Whether it is open until it is opened or closed.
    pub open: bool,
    pub selected: bool,
    /// What a click selects; None: a click opens and closes it.
    pub select: Option<SelectVm>,
    pub shown: bool,
    pub children: Vec<TreeNodeVm>,
}

impl TreeGroupVm {
    /// A group `row` with `icon` and `label` (its tooltip too), open, with nothing more.
    pub(crate) fn new(row: RowId, icon: IconId, label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            row,
            title: label.clone(),
            label,
            icon,
            count: None,
            eye: None,
            loading: None,
            actions: Vec::new(),
            menu: Vec::new(),
            open: true,
            selected: false,
            select: None,
            shown: true,
            children: Vec::new(),
        }
    }
}

/// An item: its icon and name, its value (where a position is, the tool an operation runs
/// with), its eye, its errors' count, its actions and menu, its name to rename in place, and
/// whether it is muted (suppressed).
#[derive(Clone, Debug, PartialEq)]
pub struct TreeItemVm {
    pub row: RowId,
    pub icon: IconId,
    /// A material's swatch, drawn in place of its icon.
    pub swatch: Option<Finish>,
    pub label: String,
    /// Its tooltip: its name, or what the value leaves out (every tool an operation runs with).
    pub title: String,
    /// What it shows at its end, giving its place to the actions while the row is hovered or
    /// selected.
    pub value: Option<TreeValueVm>,
    /// Its eye: whether it shows in the 3D view.
    pub eye: Option<EyeVm>,
    /// Its errors' count.
    pub badge: Option<BadgeVm>,
    /// Its actions, in order at its end while the row is hovered or selected (a lock that is on
    /// stays).
    pub actions: Vec<TreeActionVm>,
    /// Its row's menu: its actions by their verbs.
    pub menu: Vec<MenuEntryVm>,
    /// Its name, renamed in place on a double-click, its pencil or its menu's Rename.
    pub rename: Option<TextFieldVm>,
    /// Drawn faint: it is suppressed (or what holds it is), or its name stands for what it is
    /// empty of (Stock while the setup has none).
    pub muted: bool,
    /// Whether it is open until it is opened or closed.
    pub open: bool,
    pub selected: bool,
    /// What a click selects; None: a click opens and closes it.
    pub select: Option<SelectVm>,
    pub shown: bool,
    pub children: Vec<TreeNodeVm>,
}

impl TreeItemVm {
    /// An item `row` with `icon` and `label` (its tooltip too), open, with nothing more.
    pub(crate) fn new(row: RowId, icon: IconId, label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            row,
            icon,
            swatch: None,
            title: label.clone(),
            label,
            value: None,
            eye: None,
            badge: None,
            actions: Vec::new(),
            menu: Vec::new(),
            rename: None,
            muted: false,
            open: true,
            selected: false,
            select: None,
            shown: true,
            children: Vec::new(),
        }
    }
}

/// What an item shows at its end; a position not known shows nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeValueVm {
    /// Where a position is.
    Axes(XyzVm),
    /// The tool an operation or a toolpath runs with, in the tree's tool column.
    Tool(TreeToolVm),
}

/// An operation's or a toolpath's tool: "T3 Ø3.175 mm Flat End Mill", drawn from its dimensions
/// before it.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeToolVm {
    /// The tool drawn from its dimensions; a wrench without them.
    pub picture: Option<ToolPictureVm>,
    pub text: String,
    /// "+1" when the operation uses more tools.
    pub more: Option<String>,
}

/// An action at a row's end.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeActionVm {
    Action(ActionVm),
    /// A lock: on while locked, and then shown whether the row is hovered or not.
    Toggle(ToggleVm),
    /// The pencil that opens the name for editing ("Rename Vise corner").
    Rename(String),
}

/// An eye: whether its items show, and what clicking it emits (a command per item), refused
/// without any ("There are no fixtures of Setup 1.").
#[derive(Clone, Debug, PartialEq)]
pub struct EyeVm {
    /// The eye: "Hide L-bracket in the 3D view" (its tooltip), `Eye` while its items show,
    /// `EyeOff` while they are hidden.
    pub action: ActionVm,
    /// Its row's menu entry: "Hide", "Show"; "Show All" / "Hide All".
    pub item: ActionVm,
}

/// What a click on a row selects, as commands in order (the setup, then what of it is
/// selected); a ⌘-click and a Shift-click where the row is one of several to select together
/// (a toolpath, a path).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectVm {
    pub commands: Vec<Command>,
    /// ⌘-click: it added to the selection, or taken away.
    pub toggle: Option<Vec<Command>>,
    /// Shift-click: its peers from the one selected first up to it.
    pub range: Option<Vec<Command>>,
}

impl SelectVm {
    /// A click sending `commands`, a ⌘- or Shift-click the same.
    pub fn new(commands: Vec<Command>) -> Self {
        Self { commands, toggle: None, range: None }
    }

    /// What a click with `command` (⌘) or `shift` held sends.
    pub fn commands(&self, command: bool, shift: bool) -> &[Command] {
        let chosen = match (command, shift) {
            (true, _) => self.toggle.as_deref(),
            (false, true) => self.range.as_deref(),
            (false, false) => None,
        };
        chosen.unwrap_or(&self.commands)
    }
}

/// A row id and the rows it lies under, from the tree's root down.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RevealVm {
    pub row: RowId,
    pub ancestors: Vec<RowId>,
}

/// What the chevron that opens or closes the row `label` says ("Collapse Setup 1").
pub fn chevron_label(open: bool, label: &str) -> String {
    match open {
        true => format!("Collapse {label}"),
        false => format!("Expand {label}"),
    }
}
