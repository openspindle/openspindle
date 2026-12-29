//! The models' trees (model-tab-plan.md, "Model tree"): the node builders a model's document and
//! the setup tree share. A model is one node that holds its Coordinates (its Origin and its named
//! points) and then the models it is made of, each built the same way: from a document's model
//! (its root `Node`, by `NodePath`), or from a setup's assembly as it places it
//! (`NodeOutline`). Both build their Coordinates with `coordinates` and `coordinate`.

use openspindle_app::DesignItem;

use super::design_inspector::ModelEdits;
use openspindle_ports::composition::{Category, Entity, GeometryRef, Node, NodeId, NodeOutline, NodePath};
use openspindle_ports::{Frame3, SetupId};

use crate::icon::IconId;
use crate::vm::{
    ActionVm, BadgeVm, MenuEntryVm, RowId, SelectVm, TreeActionVm, TreeGroupVm, TreeItemVm, TreeNodeVm,
    TreeValueVm, XyzVm,
};

/// Whether `text` holds the search `query` (lower case); true without one.
pub(super) fn hits(query: &str, text: &str) -> bool {
    query.is_empty() || text.to_lowercase().contains(query)
}

// ---------------------------------------------------------------------------------------------
// Coordinates, as both trees show them

/// A row of a Coordinates group: an Origin or a named point, and where it is.
pub(super) struct Coordinate<'a> {
    pub row: RowId,
    pub icon: IconId,
    pub name: &'a str,
    pub value: Option<XyzVm>,
    pub selected: bool,
    /// What a click on it selects; None for a row that selects nothing.
    pub select: Option<SelectVm>,
}

/// The item of `coordinate`: it shows when its group matched the search (`matched`) or its name
/// does.
fn coordinate(query: &str, matched: bool, coordinate: Coordinate<'_>) -> TreeItemVm {
    let mut item = TreeItemVm::new(coordinate.row, coordinate.icon, coordinate.name);
    item.title = coordinate.name.to_owned();
    item.value = coordinate.value.map(TreeValueVm::Axes);
    item.selected = coordinate.selected;
    item.select = coordinate.select;
    item.shown = matched || hits(query, coordinate.name);
    item
}

/// A Coordinates group, its rows made by `rows` (given whether the group matched the search, by
/// its name or by what holds it, `all`), with `add` at its end and in its menu; `open` until it
/// is closed.
fn coordinates(
    row: RowId,
    query: &str,
    all: bool,
    add: Option<ActionVm>,
    open: bool,
    rows: impl FnOnce(bool) -> Vec<TreeNodeVm>,
) -> TreeNodeVm {
    let matched = all || hits(query, "Points");
    let children = rows(matched);
    let mut group = TreeGroupVm::new(row, IconId::LocateFixed, "Points");
    if let Some(add) = add {
        group.menu = vec![entry(&add, "Add Point")];
        group.actions = vec![TreeActionVm::Action(add)];
    }
    group.open = open;
    group.shown = matched || children.iter().any(TreeNodeVm::shown);
    group.children = children;
    TreeNodeVm::group(group)
}

// ---------------------------------------------------------------------------------------------
// A model's document

/// What a model's document's tree is built from besides its model.
pub(super) struct TreeInput<'a> {
    /// What names its document among the trees on show, which its rows' ids start with.
    pub prefix: &'a str,
    /// The search, lower case; empty for none.
    pub query: &'a str,
    /// What is selected of it.
    pub selection: Option<&'a DesignItem>,
    /// What a click on a node selects.
    pub select: &'a dyn Fn(DesignItem) -> SelectVm,
}

impl TreeInput<'_> {
    /// The row id of `item`.
    pub(super) fn row(&self, item: &DesignItem) -> RowId {
        RowId::design(self.prefix, item)
    }
}

/// The edits a model's tree offers: Add Point at the end of each model's Coordinates and in its
/// menu, Remove on each model's row and in its menu, Remove on each point's row and
/// in its menu (`remove` of its model, its id and its name); each None where the model cannot
/// change.
pub(super) struct Edits<'a> {
    pub add: &'a dyn Fn(&NodePath) -> Option<ActionVm>,
    pub remove: &'a dyn Fn(&NodePath, &str, &str) -> Option<ActionVm>,
    pub model: &'a dyn Fn(&NodePath) -> Option<ModelEdits>,
}

/// `action` as a row's menu entry: the verb `label` alone, no icon.
fn entry(action: &ActionVm, label: &str) -> MenuEntryVm {
    MenuEntryVm::action(ActionVm { label: label.to_owned(), icon: None, ..action.clone() })
}

/// Remove, as every tree draws it.
fn removing(action: ActionVm) -> ActionVm {
    action.with_icon(IconId::X)
}

/// The tree of a model's document: its root `node`, named `name`, with its Coordinates and the
/// models it is made of, each the same. `all`: what holds it matched the search.
pub(super) fn model_node(
    name: &str,
    node: &Node,
    path: &NodePath,
    input: &TreeInput<'_>,
    edits: &Edits<'_>,
    all: bool,
) -> TreeNodeVm {
    let matched = all || hits(input.query, name);
    let mut children = vec![model_coordinates(node, path, input, edits, matched)];
    children.extend(
        node.children
            .iter()
            .map(|child| model_node(&child.name, child, &path.child(&child.id), input, edits, matched)),
    );
    let item = DesignItem::Model(path.clone());
    let mut row = TreeItemVm::new(input.row(&item), IconId::Box, name);
    row.selected = input.selection == Some(&item);
    row.select = Some((input.select)(item));
    row.shown = matched || children.iter().any(TreeNodeVm::shown);
    row.children = children;
    let removal = (edits.model)(path).and_then(|offered| offered.remove).map(removing);
    if let Some(remove) = removal {
        row.menu = vec![entry(&remove, "Remove")];
        row.actions = vec![TreeActionVm::Action(remove)];
    }
    TreeNodeVm::item(row)
}

/// The Coordinates of the model `node` at `path`: its Origin, where it is mounted in its parent
/// (the root's at 0, 0, 0), and its named points in its own frame; Add Point at its end.
fn model_coordinates(
    node: &Node,
    path: &NodePath,
    input: &TreeInput<'_>,
    edits: &Edits<'_>,
    all: bool,
) -> TreeNodeVm {
    let row = RowId::design_coordinates(input.prefix, path);
    let add = (edits.add)(path).map(|add| add.with_icon(IconId::Plus));
    coordinates(row, input.query, all, add, true, |matched| {
        let origin = Coordinate {
            row: input.row(&DesignItem::Origin(path.clone())),
            icon: IconId::Axis3d,
            name: "Origin",
            value: Some(XyzVm::of(node.transform.origin)),
            selected: false,
            select: None,
        };
        let mut rows = vec![TreeNodeVm::item(coordinate(input.query, matched, origin))];
        rows.extend(node.points.iter().map(|point| {
            let item = DesignItem::Point { holder: path.clone(), id: point.id.clone() };
            let named = Coordinate {
                row: input.row(&item),
                icon: IconId::Crosshair,
                name: &point.name,
                value: Some(XyzVm::of(point.position)),
                selected: input.selection == Some(&item),
                select: Some((input.select)(item)),
            };
            let mut row = coordinate(input.query, matched, named);
            if let Some(remove) = (edits.remove)(path, &point.id, &point.name).map(removing) {
                row.menu = vec![entry(&remove, "Remove")];
                row.actions = vec![TreeActionVm::Action(remove)];
            }
            TreeNodeVm::item(row)
        }));
        rows
    })
}

// ---------------------------------------------------------------------------------------------
// A setup's assembly

/// A category as the panels name it.
pub(super) fn category_label(category: Category) -> &'static str {
    match category {
        Category::Machine => "Machine",
        Category::Fixture => "Fixture",
    }
}

/// What a setup's tree makes of an occurrence: its row, its root node with what its occurrence has (its eye,
/// actions and menu), and the occurrences under it, each the same. `all`: what holds it matched the
/// search.
pub(super) trait OccurrenceRows {
    fn occurrence_row(&self, member: &NodeOutline, all: bool) -> TreeNodeVm;
}

/// What the nodes of a setup's assembly are built from besides their outline.
pub(super) struct NodeInput<'a> {
    /// The setup, whose rows they are.
    pub setup: &'a SetupId,
    /// The search, lower case; empty for none.
    pub query: &'a str,
    /// The frame their positions are read in, the setup's WCS; None while it is not placed.
    pub wcs: Option<Frame3>,
    /// The occurrence that is the setup's work origin, a point itself.
    pub wcs_use: Option<&'a NodeId>,
    /// Whether a node is selected, and what a click on it selects.
    pub node: &'a dyn Fn(&NodeOutline) -> (bool, SelectVm),
    /// Whether a point is selected, and what a click on it selects.
    pub point: &'a dyn Fn(&GeometryRef) -> (bool, SelectVm),
}

impl NodeInput<'_> {
    /// Where a place on the bed is in the setup's WCS; None while that is not placed.
    fn value(&self, at: Option<[f64; 3]>) -> Option<XyzVm> {
        let (wcs, at) = self.wcs.zip(at)?;
        Some(XyzVm::of(wcs.local(at)))
    }
}

/// Every occurrence of the composition under `root` (its root first), as the tree shows them: each occurrence's
/// root node, each before the occurrences under it.
pub(super) fn uses(root: &NodeOutline) -> Vec<&NodeOutline> {
    let mut found = vec![root];
    for child in &root.children {
        found.extend(uses_below(child));
    }
    found
}

fn uses_below(node: &NodeOutline) -> Vec<&NodeOutline> {
    let mut found = Vec::new();
    if node.node.node.is_root() {
        found.push(node);
    }
    for child in &node.children {
        found.extend(uses_below(child));
    }
    found
}

/// The models `node` is made of: its children of its own use.
fn made_of(node: &NodeOutline) -> impl Iterator<Item = &NodeOutline> {
    node.children.iter().filter(move |child| child.node.occurrence == node.node.occurrence)
}

/// The occurrences under the occurrence whose root is `node` (`Setup::parent`): its children of other occurrences.
pub(super) fn occurrences_under(node: &NodeOutline) -> impl Iterator<Item = &NodeOutline> {
    node.children.iter().filter(move |child| child.node.occurrence != node.node.occurrence)
}

/// The item of the node `node`, labelled `label`: its Coordinates (but the work origin's, which
/// is a point itself), then the models it is made of, each the same, then for an occurrence's root the
/// uses under it (`uses`, None to leave them out); closed until it is opened. `decorate` gives a
/// use's root what its occurrence has (its eye, actions and menu). `all`: what holds it matched the
/// search.
pub(super) fn composition_node(
    node: &NodeOutline,
    label: &str,
    input: &NodeInput<'_>,
    all: bool,
    decorate: &dyn Fn(&mut TreeItemVm),
    uses: Option<&dyn OccurrenceRows>,
) -> TreeNodeVm {
    let matched = all || hits(input.query, label);
    // The work origin is a point itself: no Coordinates of its own.
    let mut children = match input.wcs_use == Some(&node.node.occurrence) {
        true => Vec::new(),
        false => vec![node_coordinates(node, input, matched)],
    };
    children.extend(
        made_of(node).map(|child| composition_node(child, &child.name, input, matched, &|_| (), None)),
    );
    if let Some(uses) = uses {
        children.extend(occurrences_under(node).map(|member| uses.occurrence_row(member, matched)));
    }
    let (selected, select) = (input.node)(node);
    let mut item = TreeItemVm::new(RowId::node(input.setup, &node.node), IconId::Box, label);
    item.badge = (!node.problems.is_empty()).then(|| {
        BadgeVm::new(node.problems.len().to_string(), crate::vm::Severity::Error.tone())
            .with_tooltip(node.problems.join("\n"))
    });
    item.open = false;
    item.selected = selected;
    item.select = Some(select);
    item.shown = matched || children.iter().any(TreeNodeVm::shown);
    item.children = children;
    decorate(&mut item);
    TreeNodeVm::item(item)
}

/// The Coordinates group of `node`: its Origin and its named points, where they
/// are relative to the setup's WCS; closed until it is opened.
fn node_coordinates(node: &NodeOutline, input: &NodeInput<'_>, all: bool) -> TreeNodeVm {
    coordinates(RowId::node_coordinates(input.setup, &node.node), input.query, all, None, false, |matched| {
        let point = |id: Entity, icon: IconId, name: &str, at: Option<[f64; 3]>| {
            let point = GeometryRef::new(&node.node, id);
            let (selected, select) = (input.point)(&point);
            let row = Coordinate {
                row: RowId::point(input.setup, &point),
                icon,
                name,
                value: input.value(at),
                selected,
                select: Some(select),
            };
            TreeNodeVm::item(coordinate(input.query, matched, row))
        };
        let mut rows = vec![point(Entity::Origin, IconId::Axis3d, "Origin", node.origin)];
        rows.extend(node.points.iter().map(|held| {
            let named = &held.point;
            point(Entity::Point(named.id.clone()), IconId::Crosshair, &named.name, Some(named.position))
        }));
        rows
    })
}
