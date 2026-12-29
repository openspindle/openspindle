//! Tables and code listings, one shape each: a table's columns and rows of cells
//! (`widgets::table`), and a program listed by line (`widgets::code_listing`).

use std::collections::BTreeMap;
use std::sync::Arc;

use openspindle_app::{Command, JobCmd};

use super::{
    ActionVm, BadgeVm, ChoiceActionVm, FieldKindVm, ListingModel, MediaVm, MenuEntryVm, Severity, XyzVm,
};
use crate::vm::Availability;

/// A table: its column heads and its rows. A table whose columns have no labels has no head row
/// (a list of values and what they are).
#[derive(Clone, Debug, PartialEq)]
pub struct TableVm {
    pub columns: Vec<TableColumnVm>,
    pub rows: Vec<TableRowVm>,
}

/// A column's head: its label (explained by its hint), how wide it is, which side its cells
/// keep to, and whether the rows are sorted by it.
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumnVm {
    /// Title Case: "Diameter", "Flutes"; empty for a column that needs none (a picture's).
    pub label: String,
    pub hint: Option<String>,
    pub width: ColumnWidth,
    pub align: CellAlign,
    /// The way the rows are sorted by it, while they are.
    pub sorted: Option<SortDirection>,
    /// What a click on its head emits: sorting by it, the other way when it is the sort already.
    pub sort: Option<ActionVm>,
}

impl TableColumnVm {
    /// A column `label` sharing the room left, its cells at their start, not sorted by.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            width: ColumnWidth::Fill,
            align: CellAlign::Start,
            sorted: None,
            sort: None,
        }
    }

    /// The same column, as wide as `width` says.
    pub fn with_width(mut self, width: ColumnWidth) -> Self {
        self.width = width;
        self
    }

    /// The same column, its cells at their end (numbers).
    pub fn at_end(mut self) -> Self {
        self.align = CellAlign::End;
        self
    }

    /// The same column, its label explained by `hint`.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same column, sorting by it with `sort`, the rows sorted by it `sorted` while they are.
    pub fn sortable(mut self, sort: ActionVm, sorted: Option<SortDirection>) -> Self {
        self.sort = Some(sort);
        self.sorted = sorted;
        self
    }
}

/// How wide a column is: the table's widths come from the theme, never from a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColumnWidth {
    /// An equal share of the room the other columns leave.
    #[default]
    Fill,
    /// As wide as its widest cell or its label.
    Fit,
}

/// Which side of its column a cell keeps to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellAlign {
    #[default]
    Start,
    /// Numbers, so their digits line up.
    End,
}

/// The way rows are sorted by a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// A row of a table: its cells, one per column, whether it is selected, what a click on it does,
/// its row actions (at its end while it is hovered, and in its menu too) and its right-click menu.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRowVm {
    /// Salts the row's id: stable while the row is the same thing.
    pub id: String,
    pub cells: Vec<CellVm>,
    pub selected: bool,
    pub open: Option<ActionVm>,
    pub actions: Vec<ActionVm>,
    pub menu: Vec<MenuEntryVm>,
}

impl TableRowVm {
    /// A row `id` of `cells`, with nothing more.
    pub fn new(id: impl Into<String>, cells: Vec<CellVm>) -> Self {
        Self { id: id.into(), cells, selected: false, open: None, actions: Vec::new(), menu: Vec::new() }
    }

    /// The same row, selected while `selected`.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The same row, emitting `open` when clicked.
    pub fn with_open(mut self, open: ActionVm) -> Self {
        self.open = Some(open);
        self
    }

    /// The same row, `action` at its end while hovered and in its menu.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.menu.push(MenuEntryVm::action(action.clone()));
        self.actions.push(action);
        self
    }

    /// The same row, `entries` in its menu after what it has.
    pub fn with_menu(mut self, entries: impl IntoIterator<Item = MenuEntryVm>) -> Self {
        self.menu.extend(entries);
        self
    }
}

/// A table's cell.
#[derive(Clone, Debug, PartialEq)]
// Built afresh each frame and moved once: boxing would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum CellVm {
    /// Nothing in it.
    Empty,
    Text(String),
    /// A name over a muted line, led by a check while `checked` (a tool in use).
    Titled {
        title: String,
        description: String,
        checked: bool,
    },
    /// A value: its digits in the numeric face.
    Numeric(String),
    Media(MediaVm),
    /// X, Y and Z, each led by its letter.
    Xyz(XyzVm),
    Badge(BadgeVm),
    /// A control, without a label of its own: its column names it (a name or a position to edit,
    /// a flag).
    Control(FieldKindVm),
    /// One of the row's choices, marked while it is the one chosen (a radio).
    Choice(ChoiceActionVm),
}

/// A program listed by line (`widgets::code_listing`): its lines and the headers between them,
/// the line on show (highlighted, and kept in view while it moves), the lines marked by what is
/// found on them, and whether a click on a line or a key moves the line on show.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeListingVm {
    /// The same `Arc` while the program is the same.
    pub model: Arc<ListingModel>,
    /// The 1-based line on show; None for none.
    pub line: Option<u32>,
    /// The worst finding on each line that has one.
    pub marks: Arc<BTreeMap<u32, Severity>>,
    /// Whether the line on show can be moved, and why not; None for a listing that only shows.
    pub seek: Option<Availability>,
    /// The line on show is scrolled into view when it or the program changes; off, the listing
    /// stays where the user left it.
    pub follow: bool,
    /// The line the program starts from when not the first: the lines before it are not played.
    pub start: Option<u32>,
    /// Whether a line's menu can make it the line Run starts from; None for a listing without one.
    pub start_from: Option<Availability>,
}

impl CodeListingVm {
    /// What `line`'s right-click menu offers.
    pub fn line_menu(&self, line: u32) -> Vec<MenuEntryVm> {
        let Some(availability) = &self.start_from else { return Vec::new() };
        let command = Command::Job(JobCmd::StartLine(Some(u64::from(line))));
        let action = ActionVm::new("Start from Here", command, availability.clone());
        vec![MenuEntryVm::Action { action, shortcut: None }]
    }
}
