//! Where a probing operation starts: over the probe's position, or over a stored
//! anchor of the setup's device plus an offset, as setup items keep their points relative to an
//! anchor. Its height, when an operation takes one, is a height on the bed, like theirs.

use openspindle_machine_contract::Invalid;
use openspindle_machine_contract::anchors::MachineAnchor;
use openspindle_machine_contract::primitives::{COORDINATE_LIMIT, utf16_length};
use serde::{Deserialize, Serialize};

use crate::anchors::positions::is_anchor_xy;
use crate::geometry::frame::{XY, plus};
use crate::geometry::millimetres::EPSILON;
use crate::geometry::rect::Rect;
use crate::models::composition::Point;
use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::setup::machine::{anchors_from_device, is_added_anchor, setup_anchors, table_to_machine};
use crate::setup::setup::Setup;
use openspindle_nc::numbers::number_text;
use openspindle_nc::numbers::round_millimetres;

/// Why a coordinate is outside the supported range, naming its axis; None within it.
fn coordinate_issue(label: &str, value: f64) -> Option<String> {
    if !value.is_finite() {
        return Some(format!("{label} is required."));
    }
    (!(-COORDINATE_LIMIT..=COORDINATE_LIMIT).contains(&value)).then(|| {
        format!(
            "{label} must be from {} to {} mm.",
            number_text(-COORDINATE_LIMIT),
            number_text(COORDINATE_LIMIT)
        )
    })
}

/// The height on the bed the probe comes down to before it starts, mm; absent, it stays up.
fn height_issue(height: Option<f64>) -> Option<String> {
    height.and_then(|height| coordinate_issue("Z", height))
}

/// Stored anchor IDs: 1–200 characters without control characters.
fn anchor_id_issues(id: &str) -> Vec<String> {
    let mut issues = vec![];
    if id.is_empty() {
        issues.push("Select an anchor.".to_owned());
    }
    if utf16_length(id) > 200 {
        issues.push("Anchor IDs have at most 200 characters.".to_owned());
    }
    if id.chars().any(|character| (character as u32) < 32) {
        issues.push("Anchor IDs cannot contain control characters.".to_owned());
    }
    issues
}

/// Where the operator positions the probe before Run; X and Y are the probe's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbePositionPlacement {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// The machine already holds the probe where the user brought it, as an interactive run
    /// starts: it starts exactly there, its tool change changing nothing. Never stored.
    #[serde(skip)]
    pub held: bool,
}

/// Whether a placement starts where the machine already holds the probe
/// (`ProbePositionPlacement::held`).
pub fn held_start(placement: &ProbePlacement) -> bool {
    matches!(placement, ProbePlacement::ProbePosition(position) if position.held)
}

/// G53 travel to a stored anchor of the setup's device, plus an offset in X and Y, at the height
/// the probe travels at on the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnchorPlacement {
    pub anchor_id: String,
    /// X and Y relative to the anchor's machine XY, mm.
    pub offset: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProbePlacement {
    ProbePosition(ProbePositionPlacement),
    Anchor(AnchorPlacement),
}

impl Default for ProbePlacement {
    fn default() -> Self {
        Self::ProbePosition(ProbePositionPlacement::default())
    }
}

impl ProbePlacement {
    /// From the probe's position, with no height.
    pub fn probe_position() -> Self {
        Self::default()
    }

    /// Every reason the placement is invalid, in field order, as zod lists them.
    pub fn issues(&self) -> Vec<String> {
        match self {
            Self::ProbePosition(placement) => height_issue(placement.height).into_iter().collect(),
            Self::Anchor(placement) => {
                let mut issues = anchor_id_issues(&placement.anchor_id);
                issues.extend(coordinate_issue("X", placement.offset[0]));
                issues.extend(coordinate_issue("Y", placement.offset[1]));
                issues.extend(height_issue(placement.height));
                issues
            }
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        self.issues().into_iter().next().map_or(Ok(()), |issue| Err(Invalid::new(issue)))
    }
}

/// The height on the bed a placement starts at; None where the probe stays at its travel height.
pub fn placement_height(placement: &ProbePlacement) -> Option<f64> {
    match placement {
        ProbePlacement::ProbePosition(placement) => placement.height,
        ProbePlacement::Anchor(placement) => placement.height,
    }
}

/// The setup's device and its anchors on the machine. A setup gives it (`placement_context`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacementContext<'a> {
    pub device_id: Option<&'a str>,
    /// The setup's anchors (`setup_anchors`), each at its machine X and Y; none on a machine no
    /// machine definition has.
    pub anchors: Vec<MachineAnchor>,
    /// Whether the anchors are its machine model's factory places, none read from its device.
    pub factory: bool,
    /// The ids of the anchors its user added, which its device's first places.
    pub added: Vec<String>,
    /// The setup's work origin's height on the bed, which work Z0 is on; the bed's top where it
    /// is on the part, which a context has none of.
    pub work_origin_z: f64,
}

impl PlacementContext<'_> {
    /// X and Y in table coordinates of a machine position: its distance from the first anchor, the
    /// table's origin; None without anchors.
    pub fn to_table(&self, [x, y]: XY) -> Option<XY> {
        let first = self.anchors.first()?;
        Some([round_millimetres(x - first.x), round_millimetres(y - first.y)])
    }
}

/// A setup's anchors (`setup_anchors`), each at its machine X and Y; none on a machine no machine definition has.
pub fn machine_anchors(plate: &Setup) -> Vec<MachineAnchor> {
    let (setup, models) = (&plate.assembly, &plate.source());
    let Some(to_machine) = table_to_machine(setup, models) else { return Vec::new() };
    setup_anchors(setup, models)
        .into_iter()
        .map(|anchor| {
            let [x, y] = to_machine(anchor.position);
            MachineAnchor { id: anchor.id, name: anchor.name, x, y }
        })
        .collect()
}

/// Where a setup's probing operations start: its device, its anchors and its work origin.
pub fn placement_context(plate: &Setup) -> PlacementContext<'_> {
    let setup = &plate.assembly;
    PlacementContext {
        device_id: setup.device_id.as_deref(),
        anchors: machine_anchors(plate),
        factory: !anchors_from_device(setup, &plate.source()),
        added: setup_anchors(setup, &plate.source())
            .into_iter()
            .filter(|anchor| is_added_anchor(setup, &anchor.id, &plate.source()))
            .map(|anchor| anchor.id)
            .collect(),
        work_origin_z: plate.work_origin().map_or(0.0, |origin| origin[2]),
    }
}

/// A start at a stored anchor plus an offset: travel to machine XY (G53), then the operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorStart {
    pub anchor: MachineAnchor,
    /// Whether the anchor is at its machine model's factory place, not read from its device.
    pub factory: bool,
    /// Where the program travels to, in machine coordinates.
    pub machine: XY,
}

/// Where an operation starts on the machine: where the operator put the probe, or over a stored
/// anchor plus the placement's offset, which the program travels to first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProbeStart {
    ProbePosition,
    Anchor(AnchorStart),
}

/// Why a placement has no start on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlacementFailure {
    AnchorSnapshotMissing,
    AnchorUnavailable,
    OutOfRange,
}

/// An operation that probes where it starts, and nowhere else.
pub const AT_START: Rect = Rect { min: [0.0, 0.0], max: [0.0, 0.0] };

/// Where a placement starts on the machine, for an operation that probes within `footprint`
/// around its start (None: `AT_START`): the setup must have anchors and the anchor among them, and
/// all of the footprint must lie within the supported coordinate range.
/// Failures keep the order of these checks.
pub fn resolve_placement(
    placement: &ProbePlacement,
    context: &PlacementContext<'_>,
    footprint: Option<Rect>,
) -> Result<ProbeStart, PlacementFailure> {
    let ProbePlacement::Anchor(placement) = placement else {
        return Ok(ProbeStart::ProbePosition);
    };
    let footprint = footprint.unwrap_or(AT_START);
    if context.anchors.is_empty() {
        return Err(PlacementFailure::AnchorSnapshotMissing);
    }
    let Some(anchor) = context.anchors.iter().find(|item| item.id == placement.anchor_id) else {
        return Err(PlacementFailure::AnchorUnavailable);
    };
    let machine = plus([anchor.x, anchor.y], placement.offset);
    if !is_anchor_xy(plus(machine, footprint.min)) || !is_anchor_xy(plus(machine, footprint.max)) {
        return Err(PlacementFailure::OutOfRange);
    }
    Ok(ProbeStart::Anchor(AnchorStart { anchor: anchor.clone(), factory: context.factory, machine }))
}

/// The anchors a placement can be relative to: the setup's (`setup_anchors`), each on the bed.
pub fn placement_anchors(plate: &Setup) -> Vec<Point> {
    setup_anchors(&plate.assembly, &plate.source())
}

/// The anchored placement of a bed point: relative to the current (or last) anchor while the
/// setup has it, otherwise to the first, the bed's origin (Anchor 1 on the Z1). The offset is the
/// point's distance from the anchor on the bed, which the G53 travel repeats in machine
/// coordinates. None when the setup has no anchors.
pub fn anchor_placement_at(
    point: XY,
    anchors: &[Point],
    current: &ProbePlacement,
    last: Option<&AnchorPlacement>,
) -> Option<AnchorPlacement> {
    let previous = match current {
        ProbePlacement::Anchor(current) => Some(current),
        ProbePlacement::ProbePosition(_) => last,
    };
    let anchor = previous
        .and_then(|previous| anchors.iter().find(|item| item.id == previous.anchor_id))
        .or_else(|| anchors.first())?;
    Some(AnchorPlacement {
        anchor_id: anchor.id.clone(),
        offset: [
            round_millimetres(point[0] - anchor.position[0]),
            round_millimetres(point[1] - anchor.position[1]),
        ],
        height: None,
    })
}

/// A grid that runs after an operation, and whether it follows it directly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaterGrid<'a> {
    pub placement: &'a ProbePlacement,
    /// Next in the setup without a Pause before, so the probe has not moved in between.
    pub adjacent: bool,
}

/// The grids after an operation, which measure their heights from their own start.
pub fn later_grids<'a>(plate: &'a Setup, operation: &Operation) -> Vec<LaterGrid<'a>> {
    let Some(index) = plate.operations.iter().position(|item| item.id == operation.id) else {
        return vec![];
    };
    plate
        .operations
        .iter()
        .skip(index + 1)
        .enumerate()
        .filter_map(|(offset, later)| match &later.source {
            OperationSource::Probing(ProbingSource::Grid(source)) => Some(LaterGrid {
                placement: &source.params.placement,
                adjacent: offset == 0 && !later.stop_before,
            }),
            _ => None,
        })
        .collect()
}

/// A grid measures heights relative to its first point, and a touch-off sets work Z from the
/// position without compensation. Work Z set after the grid is therefore exact anywhere; set
/// before it, only where the grid starts: whether each later grid starts where this placement
/// touches.
pub fn touches_grid_starts(touch: &ProbePlacement, later: &[LaterGrid<'_>]) -> bool {
    later.iter().all(|grid| probes_grid_start(touch, grid))
}

fn probes_grid_start(touch: &ProbePlacement, grid: &LaterGrid<'_>) -> bool {
    match (grid.placement, touch) {
        // A grid from the probe's position starts where the probe is: above the point just touched.
        (ProbePlacement::ProbePosition(_), _) => grid.adjacent,
        (ProbePlacement::Anchor(placement), ProbePlacement::Anchor(touch)) => {
            touch.anchor_id == placement.anchor_id
                && (touch.offset[0] - placement.offset[0]).abs() <= EPSILON
                && (touch.offset[1] - placement.offset[1]).abs() <= EPSILON
        }
        (ProbePlacement::Anchor(_), ProbePlacement::ProbePosition(_)) => false,
    }
}
