//! Arrange mode's view models (P20): the Move and Lock tools, the context menu,
//! Move along, and the points moves snap to.

use std::sync::Arc;

use openspindle_app::{Command, MoveAlong, PrepareCmd};
use openspindle_ports::composition::{Category, NodeId, OccurrenceEdit};
use openspindle_ports::{BoundingBox, Edit, ItemRef, Outline, SetupId, SetupOutline};
use openspindle_scene::PickId;

use super::{ActionVm, Availability, ChoiceActionVm, MenuEntryVm, ToggleVm};
use crate::scene_build::ScenePick;

/// A picked point and the one right-clicked, each with its label and position.
pub type AlignedPoints<'a> = ((&'a str, [f64; 3]), (&'a str, [f64; 3]));

/// How a point shows while moving: on the item being moved, on something else, or one of the
/// device's stored anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerStyle {
    Own,
    Target,
    Anchor,
}

/// One of the ways a move goes, in the context menu's Move along group.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveAlongVm {
    pub axes: MoveAlong,
    /// The key that keeps a move to it: X, Y or Z.
    pub shortcut: Option<&'static str>,
    /// "X and Y", "X Only", …: choosing it, and whether it is the one chosen.
    pub choice: ChoiceActionVm,
}

/// Arrange mode on the Prepare page.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangeVm {
    /// The selected stock or fixture of the selected setup.
    pub target: Option<ArrangeTargetVm>,
    pub axes: MoveAlong,
    /// "X and Y", "X Only", "Y Only", "Z Only", "X, Y and Z", under "Move Along".
    pub move_along: Vec<MoveAlongVm>,
    pub move_along_label: &'static str,
    /// "Snap to Points".
    pub snap: ToggleVm,
    /// Clears the selection (Escape, a click on the bed or on nothing); None while nothing is
    /// selected.
    pub clear: Option<Command>,
    /// Ends Move (Escape).
    pub end_move: Command,
    /// The setups as the scene is built from them, for what a click in the view selects.
    pub outline: Arc<Outline>,
}

impl ArrangeVm {
    /// What a click on `pick` in the view selects, after the click's own setup selection: the
    /// stock, the part, a fixture or another model alone; the machine, a bed fixture, a flag or
    /// nothing clear it (they are what everything stands on); a toolpath changes nothing here.
    pub fn select(&self, pick: Option<&ScenePick>) -> Option<Command> {
        let select = |item: ItemRef| {
            Command::Prepare(PrepareCmd::Select {
                items: vec![item],
                mode: openspindle_app::SelectMode::Replace,
            })
        };
        let (plate, node) = match pick {
            Some(ScenePick::Toolpath { .. }) => return None,
            Some(ScenePick::Node { setup, node })
                if !pick.is_some_and(|pick| pick.is_machine(&self.outline)) =>
            {
                (setup, node)
            }
            Some(ScenePick::Node { .. } | ScenePick::Flag { .. }) | None => return self.clear.clone(),
        };
        let held = self.outline.setup(plate);
        let fixture = held
            .and_then(|outline| outline.use_node(node.occurrence.as_str()))
            .is_some_and(|member| member.is(Category::Fixture));
        let stock = held.is_some_and(|outline| outline.is_stock(&node.occurrence));
        let part = held.is_some_and(|outline| outline.is_part(&node.occurrence));
        let item = match (stock, part, fixture) {
            (true, _, _) | (_, true, _) | (_, _, true) => ItemRef::of_use(plate, &node.occurrence),
            (false, false, false) => ItemRef::Node { setup: plate.clone(), node: node.clone() },
        };
        Some(select(item))
    }

    /// What pressing the key of the moves along `axes` (X, Y or Z) sends: a move kept to that
    /// axis, or back to X and Y when moves keep to it already.
    pub fn along_key(&self, axes: MoveAlong) -> Option<Command> {
        let next = match self.axes == axes {
            true => MoveAlong::Xy,
            false => axes,
        };
        let along = self.move_along.iter().find(|along| along.axes == next)?;
        Some(along.choice.action.command.clone())
    }

    /// Whether `pick` is what arranging works on now.
    pub fn is_target(&self, pick: &ScenePick) -> bool {
        let Some(target) = &self.target else { return false };
        pick.use_on(&target.setup).is_some_and(|use_id| *use_id == target.item)
    }

    /// The arrange menu's entries: the target's name over its tools, the alignment on offer
    /// (`align`: the item's picked point and the point right-clicked, each with its label and
    /// position) over the ways it goes, then the ways moves go and snapping. None without a target.
    pub fn menu(&self, align: Option<AlignedPoints<'_>>) -> Vec<MenuEntryVm> {
        let Some(target) = &self.target else { return Vec::new() };
        let mut entries = vec![MenuEntryVm::Label(target.name.clone())];
        entries.extend(target.tools.iter().cloned());
        entries.push(MenuEntryVm::Separator);
        if let Some(((from_label, from), (to_label, to))) = align {
            entries.push(MenuEntryVm::Label(target.align_title(from_label, to_label)));
            for along in &self.move_along {
                let mut action = along.choice.action.clone();
                action.command = target.align(from, to, along.axes);
                entries.push(MenuEntryVm::action(action));
            }
            entries.push(MenuEntryVm::Separator);
        }
        entries.push(MenuEntryVm::Label(self.move_along_label.to_owned()));
        for along in &self.move_along {
            entries.push(MenuEntryVm::Choice {
                choice: along.choice.clone(),
                shortcut: along.shortcut.map(str::to_owned),
            });
        }
        entries.push(MenuEntryVm::Separator);
        entries.push(MenuEntryVm::toggle(self.snap.clone()));
        entries
    }

    /// Whether `pick` is the stock or a fixture: what a right click selects to arrange.
    pub fn arranges(&self, pick: &ScenePick) -> bool {
        let ScenePick::Node { setup, node } = pick else { return false };
        let Some(plate) = self.outline.setup(setup) else { return false };
        plate.is_stock(&node.occurrence)
            || plate.use_node(node.occurrence.as_str()).is_some_and(|member| member.is(Category::Fixture))
    }
}

/// A point a move lines up by: the occurrence it moves with (the machine's for the bed's points and the
/// anchors, the work origin's for the design's), unique on the setup by its key (its
/// `GeometryRef::key`, or the toolpath corner's), what it is called, where it is in bed
/// coordinates, and whether it is one of the machine's anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapPointVm {
    pub owner: NodeId,
    pub key: String,
    pub label: String,
    pub position: [f64; 3],
    pub anchor: bool,
}

/// The item arranging works on: the selected stock or fixture, on the selected setup.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangeTargetVm {
    pub setup: SetupId,
    /// The occurrence it moves: the stock's or the fixture's.
    pub item: NodeId,
    /// "Stock", or the fixture's name as the Fixtures panel lists it.
    pub name: String,
    /// Whether it can move, and why it stays where it is.
    pub movable: Availability,
    /// Move is on and the item can move: drags and point clicks move it.
    pub moving: bool,
    /// The context menu's tools, each a toggle checked while it is on and its key at its end:
    /// Move (M), and Locked (L) for what locks. A toggle's action is the toolbar button's:
    /// "Move (M)", "Lock (L)" or "Unlock (L)", with its icon, explained by what it does,
    /// pressed while it is on. The lock's `then` ends Move when it locks the fixture being moved.
    pub tools: Vec<MenuEntryVm>,
    /// Its id in the scene, so a press on it grabs it.
    pub pick: Option<PickId>,
    /// How far its setup is drawn along X from its table coordinates.
    pub offset_x: f64,
    /// Its box on the bed, for the outline a drag shows.
    pub bounds: BoundingBox,
    /// The setup as the outline has it.
    pub(crate) outline: Arc<Outline>,
    pub(crate) setup_index: usize,
    /// The points moves line up by: the setup's (`presenter::arrange::snap_points`) and its
    /// toolpath's corners and centre.
    pub(crate) snaps: Vec<SnapPointVm>,
    /// Fixtures the views hide: their points are left out.
    pub(crate) hidden: Vec<NodeId>,
    pub(crate) snap: bool,
    pub(crate) axes: MoveAlong,
}

impl ArrangeTargetVm {
    fn setup_outline(&self) -> Option<&SetupOutline> {
        self.outline.setups.get(self.setup_index)
    }

    /// The tools' keys ("M", "L") and the action each toggles.
    pub fn tool_keys(&self) -> impl Iterator<Item = (&str, &ActionVm)> {
        self.tools.iter().filter_map(|entry| match entry {
            MenuEntryVm::Toggle { toggle, shortcut: Some(key) } => Some((key.as_str(), &toggle.action)),
            _ => None,
        })
    }

    /// Every point a move lines up by, and how each shows: a hidden fixture's left out.
    pub fn points(&self) -> impl Iterator<Item = (&SnapPointVm, MarkerStyle)> {
        self.snaps
            .iter()
            .filter(|point| !self.hidden.contains(&point.owner))
            .map(|point| (point, self.style(point)))
    }

    /// Whether a point moves with the item: its own, and the design's (its work origin's) with
    /// the stock it is machined into.
    fn style(&self, point: &SnapPointVm) -> MarkerStyle {
        let plate = self.setup_outline();
        let design = plate.is_some_and(|plate| plate.is_wcs(&point.owner) && plate.is_stock(&self.item));
        match () {
            _ if point.anchor => MarkerStyle::Anchor,
            _ if point.owner == self.item || design => MarkerStyle::Own,
            _ => MarkerStyle::Target,
        }
    }

    /// A free move's `delta`, in whole steps of a tenth of a millimetre.
    pub fn stepped(&self, delta: [f64; 3]) -> [f64; 3] {
        delta.map(|value| micrometres((value / STEP).round() * STEP))
    }

    /// The move by `delta` millimetres: of its occurrence, the design's being the work origin's.
    pub fn move_by(&self, delta: [f64; 3]) -> Command {
        let edit = OccurrenceEdit::Move { id: self.item.clone(), delta };
        Command::Edit(Edit::Occurrence { setup: self.setup.clone(), edit: Box::new(edit), model: None })
    }

    /// The move that puts `from` on `to` along `axes`; the other coordinates stay.
    pub fn align(&self, from: [f64; 3], to: [f64; 3], axes: MoveAlong) -> Command {
        self.move_by(alignment(from, to, axes))
    }

    /// The readout while a drag lasts: how far it has gone, and what it snapped to.
    pub fn drag_text(&self, delta: [f64; 3], snapped_to: Option<&str>) -> String {
        let moved = format!("X {}, Y {}, Z {}", signed(delta[0]), signed(delta[1]), signed(delta[2]));
        match snapped_to {
            Some(label) => format!("{moved} mm, on {label}"),
            None => format!("{moved} mm"),
        }
    }

    /// What hovering a point says.
    pub fn point_title(&self, point: &SnapPointVm) -> String {
        let [x, y, z] = point.position;
        format!("{} · X {}, Y {}, Z {} mm", point.label, millimetres(x), millimetres(y), millimetres(z))
    }

    /// The context menu's heading over an alignment on offer.
    pub fn align_title(&self, from: &str, to: &str) -> String {
        format!("Align {from} to {to}, along")
    }

    /// Whether drags snap to points.
    pub fn snaps(&self) -> bool {
        self.snap
    }

    pub fn axes(&self) -> MoveAlong {
        self.axes
    }
}

/// Which coordinates a move along `axes` changes.
pub fn axes_mask(axes: MoveAlong) -> [bool; 3] {
    match axes {
        MoveAlong::Xy => [true, true, false],
        MoveAlong::X => [true, false, false],
        MoveAlong::Y => [false, true, false],
        MoveAlong::Z => [false, false, true],
        MoveAlong::Xyz => [true, true, true],
    }
}

/// How the hint and the menu name a way to move.
pub fn axes_label(axes: MoveAlong) -> &'static str {
    match axes {
        MoveAlong::Xy => "X and Y",
        MoveAlong::X => "X Only",
        MoveAlong::Y => "Y Only",
        MoveAlong::Z => "Z Only",
        MoveAlong::Xyz => "X, Y and Z",
    }
}

/// The move that puts `from` on `to` along `axes`; the other coordinates stay.
pub fn alignment(from: [f64; 3], to: [f64; 3], axes: MoveAlong) -> [f64; 3] {
    let mask = axes_mask(axes);
    [0, 1, 2].map(|axis| match mask[axis] {
        true => to[axis] - from[axis],
        false => 0.0,
    })
}

/// The step free moves take, mm.
const STEP: f64 = 0.1;

/// Rounded to the micrometre, without −0.
fn micrometres(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0 + 0.0
}

/// A coordinate as hover titles show it.
fn millimetres(value: f64) -> String {
    micrometres(value).to_string()
}

/// A distance moved, its sign shown.
fn signed(value: f64) -> String {
    let rounded = micrometres(value);
    match rounded > 0.0 {
        true => format!("+{rounded}"),
        false => rounded.to_string(),
    }
}
