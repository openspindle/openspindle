//! Where a Autodesk Fusion setup puts its WCS on the bed, with every value of the setup's
//! configuration it was worked out of and where each came from (`FusionPlacementRecord`).
//!
//! Fusion places the part on its machine model by its Part Position: the part attach point on
//! the table attach point, moved by the X, Y and Z distances along the table's axes. The part
//! attach point is the box point the setup names of the box its type names (the stock's for a
//! stock box point, the model's for a model box point, the fixtures' for a fixture box point, the
//! model's where the setup has no fixture, as Fusion's help says) or the selected point, all in
//! the setup's WCS. The table attach point is the machine's point Fusion calls `O` plus
//! `getTableAttachPoint()`. The composition places the WCS so (`fusion_setup`); this records what
//! it was placed by.
//!
//! Every other value of the setup's WCS, stock and Part Position is recorded with it: the WCS's
//! orientation and origin, which the work origin follows (`fusion_work_origin`), the stock's mode,
//! kind, box, offsets and diameters, which the stock follows (`fusion_stock_kind`), the model and
//! fixture boxes, the design's axes and the setup's fixture attachment. Fusion's own
//! `getPartAttachPoint()` adds the distances along the design's axes instead; it is checked
//! against its box point, not placed by. What the bed cannot hold (the stock or the fixtures
//! below the top of what carries them) is a failed check, said, not undone.

use serde::{Deserialize, Serialize};

use super::markers::{FusionBounds, FusionFrame, FusionSetupPlacement, FusionStockOffsets};
use openspindle_domain::geometry::rotation::point_text;
use openspindle_domain::primitives::Point3;

/// How far a value rebuilt from Fusion's may be from Fusion's own and still be it, mm: the
/// markers give millimetres to the micrometre.
const SAME_VALUE: f64 = 0.005;

/// Where a value came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Provenance {
    /// Parameters of the Fusion setup, by their names, as OpenSpindle's add-in or post read them.
    SetupParameter { name: String },
    /// A call of Fusion's post processor API, as OpenSpindle's post made it.
    PostApi { call: String },
    /// A point of the setup's machine (its bed's), as the machine's model has it.
    Bed { bed: String, point: String },
    /// Worked out of the other values.
    Derived { formula: String },
}

/// The frame a point or a box is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Space {
    /// The setup's work coordinate system, the program's.
    Wcs,
    /// The machine table's axes, along which Part Position's distances go.
    Table,
    /// The machine model's coordinates.
    MachineModel,
    /// The bed's coordinates: from Anchor 1, Z 0 on the aluminium table's top.
    Bed,
}

/// Which value of the setup's configuration a record value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ValueKey {
    Machine,
    StockMode,
    StockKind,
    StockBox,
    StockOffsets,
    StockDiameters,
    ModelBox,
    FixtureBox,
    WcsOrientation,
    WcsOriginMode,
    WcsOriginBoxPoint,
    WcsOriginPoint,
    WorkOffset,
    ModelPlane,
    PartPosition,
    AttachType,
    AttachBoxPoint,
    AttachBox,
    SelectedPoint,
    PartAttachPoint,
    Distances,
    TableAttach,
    TableOrigin,
    FusionPartAttach,
    FixtureAttachment,
    WcsOrigin,
}

/// A record value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Value {
    Text(String),
    Flag(bool),
    Number(f64),
    Point(Point3),
    Bounds(FusionBounds),
    /// Three axes, X, Y and Z.
    Axes([Point3; 3]),
    Frame(FusionFrame),
}

/// A value of the setup's configuration, the frame it is in and where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordValue {
    pub key: ValueKey,
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    pub from: Provenance,
}

/// How a check came out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum CheckOutcome {
    Pass,
    Fail,
    /// It could not be made, and why.
    NotRun {
        why: String,
    },
}

/// A check of Fusion's values against each other or against the bed: what was expected, what
/// is, how far apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementCheck {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<Point3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual: Option<Point3>,
    /// The largest difference along an axis, mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<f64>,
    #[serde(flatten)]
    pub outcome: CheckOutcome,
}

/// Where a Fusion setup puts its WCS on the bed, as the last import or update from Fusion read
/// it (`fusion_placement`): every value of the setup's configuration, each with its frame and
/// where it came from, the WCS's origin on the bed it gives, the checks made and what is missing.
/// Kept on the setup it placed (`Setup::fusion_placement`), to be read against Fusion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionPlacementRecord {
    pub values: Vec<RecordValue>,
    /// The WCS's origin on the bed; None where the setup is not placed by Fusion.
    pub wcs_origin: Option<Point3>,
    pub checks: Vec<PlacementCheck>,
    /// What keeps the setup from being placed by Fusion, each said.
    pub missing: Vec<String>,
}

impl FusionPlacementRecord {
    /// The value of `key`, if the record has it.
    pub fn value(&self, key: ValueKey) -> Option<&Value> {
        self.values.iter().find(|value| value.key == key).map(|value| &value.value)
    }

    /// One line of what it found, for the log.
    pub fn summary(&self) -> String {
        let text = |key: ValueKey| match self.value(key) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let checks: Vec<String> = self
            .checks
            .iter()
            .map(|check| {
                let outcome = match &check.outcome {
                    CheckOutcome::Pass => "passed".to_owned(),
                    CheckOutcome::Fail => format!("failed by {:.3} mm", check.delta.unwrap_or(0.0)),
                    CheckOutcome::NotRun { why } => format!("not run ({why})"),
                };
                format!("{}: {outcome}", check.label)
            })
            .collect();
        match self.wcs_origin {
            Some(origin) => format!(
                "Fusion placement by Part Position ({}): WCS origin on the bed {}; checks: {}",
                format!("{} {}", text(ValueKey::AttachType), text(ValueKey::AttachBoxPoint)).trim(),
                point_text(origin),
                checks.join("; ")
            ),
            None => format!(
                "Fusion placement: not placed; missing: {}; checks: {}",
                self.missing.join(" "),
                checks.join("; ")
            ),
        }
    }

    /// Its points on the bed, each by its key: those on the bed as they are, those in the WCS
    /// where Fusion places it (none where it does not; Part Position places the WCS along the
    /// table's axes), the table attach point from `O`.
    pub fn bed_points(&self) -> Vec<(ValueKey, Point3)> {
        let origin = match self.value(ValueKey::TableOrigin) {
            Some(Value::Point(at)) => Some(*at),
            _ => None,
        };
        let plus = |a: Point3, b: Point3| [0, 1, 2].map(|i| a[i] + b[i]);
        self.values
            .iter()
            .filter_map(|item| {
                let at = match (&item.value, item.space) {
                    (Value::Point(at), Some(Space::Bed)) => *at,
                    (Value::Point(at), Some(Space::Wcs)) => plus(self.wcs_origin?, *at),
                    (Value::Frame(frame), Some(Space::Wcs)) => plus(self.wcs_origin?, frame.origin),
                    (Value::Point(at), Some(Space::MachineModel)) => plus(origin?, *at),
                    _ => return None,
                };
                Some((item.key, at))
            })
            .collect()
    }

    /// The checks it fails.
    pub fn failed(&self) -> impl Iterator<Item = &PlacementCheck> {
        self.checks.iter().filter(|check| check.outcome == CheckOutcome::Fail)
    }

    fn push(&mut self, key: ValueKey, value: Value, space: Option<Space>, from: Provenance) {
        log::debug!("Fusion setup value {key:?} = {value:?} ({space:?}) from {from:?}");
        self.values.push(RecordValue { key, value, space, from });
    }

    /// The record with where the composition placed the WCS by it (`wcs_origin`, in the bed's
    /// coordinates; None where it did not), and the checks that the stock's and the fixtures'
    /// boxes rest on or above the top of what carries them there: each its bottom and that top,
    /// None where it is not placed by Fusion.
    pub fn placed(
        &mut self,
        wcs_origin: Option<Point3>,
        stock: Option<(f64, Option<f64>)>,
        fixtures: Option<(f64, Option<f64>)>,
    ) {
        if let Some(at) = wcs_origin {
            self.wcs_origin = Some(at);
            self.push(
                ValueKey::WcsOrigin,
                Value::Point(at),
                Some(Space::Bed),
                derived("the WCS's part attach point on the machine's O + table attach point + distances (along the table's axes), the WCS along the table's axes, as the composition places it"),
            );
        }
        let not_placed = "the setup is not placed by Fusion";
        self.checks.push(on_bed_check("The stock's bottom is on or above the bed's top", stock, not_placed));
        let why = if wcs_origin.is_some() { "the setup has no fixture box" } else { not_placed };
        self.checks.push(on_bed_check(
            "The fixture box's bottom is on or above the bed's top",
            fixtures,
            why,
        ));
        for check in &self.checks {
            log::debug!("Fusion setup check: {check:?}");
        }
        log::info!("{}", self.summary());
    }
}

fn parameter(name: &str) -> Provenance {
    Provenance::SetupParameter { name: name.to_owned() }
}

fn post(call: &str) -> Provenance {
    Provenance::PostApi { call: call.to_owned() }
}

fn derived(formula: &str) -> Provenance {
    Provenance::Derived { formula: formula.to_owned() }
}

/// A relative stock's offsets as text: "sides 2, top 1, bottom 0" or each side's.
fn offsets_text(offsets: &FusionStockOffsets) -> String {
    let pairs = [
        ("sides", offsets.sides),
        ("top", offsets.top),
        ("bottom", offsets.bottom),
        ("X front", offsets.x_front),
        ("X back", offsets.x_back),
        ("Y front", offsets.y_front),
        ("Y back", offsets.y_back),
        ("Z front", offsets.z_front),
        ("Z back", offsets.z_back),
    ];
    let parts: Vec<String> =
        pairs.iter().filter_map(|(name, value)| value.map(|value| format!("{name} {value}"))).collect();
    match &offsets.mode {
        Some(mode) => format!("{mode}: {}", parts.join(", ")),
        None => parts.join(", "),
    }
}

fn largest_difference(a: Point3, b: Point3) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
}

/// The check that Fusion's own part attach point is the box point less the distances along the
/// design's axes, as Fusion's post API adds them.
fn fusion_attach_check(
    point: Option<Point3>,
    distances: Option<Point3>,
    plane: Option<[Point3; 3]>,
    fusion: Option<Point3>,
) -> PlacementCheck {
    let label = "Fusion's own part attach point (getPartAttachPoint) is the part attach point less the distances along the design's axes, as Fusion's post API adds them; recorded, not placed by".to_owned();
    match (point, distances, plane, fusion) {
        (Some(point), Some(distances), Some(plane), Some(actual)) => {
            let along: Point3 =
                [0, 1, 2].map(|i| (0..3).map(|row| distances[row] * plane[row][i]).sum::<f64>());
            let expected = [0, 1, 2].map(|i| point[i] - along[i]);
            let delta = largest_difference(expected, actual);
            PlacementCheck {
                label,
                expected: Some(expected),
                actual: Some(actual),
                delta: Some(delta),
                outcome: if delta <= SAME_VALUE { CheckOutcome::Pass } else { CheckOutcome::Fail },
            }
        }
        (point, distances, plane, actual) => {
            let lacking: Vec<&str> = [
                (point.is_none(), "the part attach point"),
                (distances.is_none(), "the distances"),
                (plane.is_none(), "the model plane"),
                (actual.is_none(), "Fusion's part attach point"),
            ]
            .iter()
            .filter(|(missing, _)| *missing)
            .map(|(_, what)| *what)
            .collect();
            PlacementCheck {
                label,
                expected: None,
                actual,
                delta: None,
                outcome: CheckOutcome::NotRun { why: format!("without {}", lacking.join(", ")) },
            }
        }
    }
}

/// The check that a box Fusion places rests on or above the top of what carries it there:
/// its bottom and that top, where it is placed.
fn on_bed_check(label: &str, placed: Option<(f64, Option<f64>)>, why_not: &str) -> PlacementCheck {
    match placed {
        Some((bottom, Some(top))) => PlacementCheck {
            label: label.to_owned(),
            expected: Some([0.0, 0.0, top]),
            actual: Some([0.0, 0.0, bottom]),
            delta: Some((top - bottom).max(0.0)),
            outcome: if bottom >= top - SAME_VALUE { CheckOutcome::Pass } else { CheckOutcome::Fail },
        },
        Some((bottom, None)) => PlacementCheck {
            label: label.to_owned(),
            expected: None,
            actual: Some([0.0, 0.0, bottom]),
            delta: None,
            outcome: CheckOutcome::NotRun { why: "nothing carries it".to_owned() },
        },
        None => PlacementCheck {
            label: label.to_owned(),
            expected: None,
            actual: None,
            delta: None,
            outcome: CheckOutcome::NotRun { why: why_not.to_owned() },
        },
    }
}

/// Part Position's part attach point in the WCS, and the box it is the setup's box point of
/// (none for a selected point) and which box that is.
#[derive(Debug, Clone, PartialEq)]
pub struct Attach {
    pub on: Option<(FusionBounds, &'static str)>,
    pub point: Point3,
}

/// What the setup's assembly gives the record: the machine's point Fusion calls `O`, in the
/// bed's coordinates, and where it is from; whether Fusion's machine is the setup's; the box of
/// the setup's fixtures in the WCS (None without fixtures); and the part attach point. Each Err
/// says why it is not there.
#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    pub table_origin: Result<(Point3, Provenance), String>,
    pub machine: Result<(), String>,
    pub fixture_box: Option<Result<FusionBounds, String>>,
    pub attach: Result<Attach, String>,
}

/// What the Fusion setup (`fusion`, its program's setup and tree markers) says of where it puts
/// its WCS on the setup's machine, with what the setup's assembly gives it (`composed`): every
/// value of its configuration, and what keeps Part Position from placing it (`missing`). The WCS
/// is placed where nothing is missing (`FusionPlacementRecord::placed`). Logged: every value at
/// debug.
pub fn fusion_placement(fusion: &FusionSetupPlacement, composed: &Composed) -> FusionPlacementRecord {
    let mut record = FusionPlacementRecord::default();
    let tree = &fusion.tree;
    let part = &fusion.part_position;
    let position = tree.part_position.clone().unwrap_or_default();
    let wcs = &fusion.wcs;
    let stock = &fusion.stock;

    // The machine model.
    if let Some(machine) = &tree.machine {
        record.push(
            ValueKey::Machine,
            Value::Text(machine.name.clone()),
            None,
            post("machineConfiguration.getDescription()"),
        );
    }

    // The stock.
    if let Some(mode) = &stock.mode {
        record.push(ValueKey::StockMode, Value::Text(mode.clone()), None, parameter("job_stockMode"));
    }
    if let Some(kind) = tree.stock.as_ref().and_then(|stock| stock.kind.clone()) {
        record.push(ValueKey::StockKind, Value::Text(kind), None, post("the stock-type parameter"));
    }
    if let Some(box_) = &tree.stock {
        record.push(ValueKey::StockBox, Value::Bounds(box_.bounds), Some(Space::Wcs), post("getWorkpiece()"));
    }
    if let Some(offsets) = &stock.offsets {
        record.push(
            ValueKey::StockOffsets,
            Value::Text(offsets_text(offsets)),
            None,
            parameter("job_stockOffsetMode, job_stockOffsetSides, Top, Bottom, X/Y/Z Front, Back"),
        );
    }
    if let Some(cylinder) = &stock.cylinder {
        let text = match (cylinder.diameter, cylinder.inner_diameter) {
            (Some(outer), Some(inner)) => format!("{outer} outside, {inner} inside"),
            (Some(outer), None) => format!("{outer}"),
            (None, Some(inner)) => format!("{inner} inside"),
            (None, None) => String::new(),
        };
        record.push(
            ValueKey::StockDiameters,
            Value::Text(text),
            None,
            post("the stock-diameter and stock-diameter-inner parameters"),
        );
    }

    // The boxes Part Position can attach by.
    if let Some(bounds) = fusion.model_box {
        let from = match fusion.model_box_from.as_deref() {
            Some("setup") => {
                parameter("surfaceXLow, surfaceYLow, surfaceZLow, surfaceXHigh, surfaceYHigh, surfaceZHigh")
            }
            _ => post("the part-lower-* and part-upper-* parameters"),
        };
        record.push(ValueKey::ModelBox, Value::Bounds(bounds), Some(Space::Wcs), from);
    }
    match &composed.fixture_box {
        Some(Ok(bounds)) => record.push(
            ValueKey::FixtureBox,
            Value::Bounds(*bounds),
            Some(Space::Wcs),
            derived("each of the setup's fixtures' model, as its use has it, at the frame Fusion sent it in"),
        ),
        Some(Err(why)) => record.missing.push(why.clone()),
        None => {}
    }

    // The WCS.
    if let Some(mode) = &wcs.orientation_mode {
        record.push(
            ValueKey::WcsOrientation,
            Value::Text(mode.clone()),
            None,
            parameter("wcs_orientation_mode"),
        );
    }
    if let Some(mode) = &wcs.origin_mode {
        record.push(ValueKey::WcsOriginMode, Value::Text(mode.clone()), None, parameter("wcs_origin_mode"));
    }
    if let Some(name) = &wcs.origin_box_point {
        record.push(
            ValueKey::WcsOriginBoxPoint,
            Value::Text(name.clone()),
            None,
            parameter("wcs_origin_boxPoint"),
        );
    }
    if let Some(picked) = &wcs.origin_point {
        record.push(
            ValueKey::WcsOriginPoint,
            Value::Point(picked.point),
            Some(Space::Wcs),
            parameter("wcs_origin_point"),
        );
    }
    if let Some(offset) = wcs.work_offset {
        record.push(ValueKey::WorkOffset, Value::Number(offset as f64), None, parameter("job_workOffset"));
    }
    if let Some(plane) = fusion.model_plane {
        record.push(
            ValueKey::ModelPlane,
            Value::Axes(plane),
            Some(Space::Wcs),
            post("section.getModelPlane()"),
        );
    }

    // Part Position.
    match position.enabled {
        Some(enabled) => {
            record.push(ValueKey::PartPosition, Value::Flag(enabled), None, parameter("job_position"))
        }
        None => record.missing.push(
            "The program does not say whether Part Position is on: post it again with OpenSpindle's post."
                .to_owned(),
        ),
    }
    if position.enabled == Some(false) {
        record.missing.push("Part Position is off in the Fusion setup.".to_owned());
    }
    if let Some(kind) = &part.attach_mode {
        record.push(
            ValueKey::AttachType,
            Value::Text(kind.clone()),
            None,
            parameter("job_positionReference_origin_mode"),
        );
    }
    if let Some(name) = &part.attach_box_point {
        record.push(
            ValueKey::AttachBoxPoint,
            Value::Text(name.clone()),
            None,
            parameter("job_positionReference_origin_boxPoint"),
        );
    }
    let attach = match &composed.attach {
        Ok(attach) => {
            match attach.on {
                Some((bounds, which)) => {
                    record.push(ValueKey::AttachBox, Value::Bounds(bounds), Some(Space::Wcs), derived(which))
                }
                None => record.push(
                    ValueKey::SelectedPoint,
                    Value::Point(attach.point),
                    Some(Space::Wcs),
                    parameter("job_positionReference_origin_point"),
                ),
            }
            record.push(
                ValueKey::PartAttachPoint,
                Value::Point(attach.point),
                Some(Space::Wcs),
                derived("The box point of the attach box, or the selected point"),
            );
            Some(attach.point)
        }
        Err(why) => {
            record.missing.push(why.clone());
            None
        }
    };
    match position.distances {
        Some(distances) => record.push(
            ValueKey::Distances,
            Value::Point(distances),
            Some(Space::Table),
            parameter("job_positionXOffset, job_positionYOffset, job_positionZOffset"),
        ),
        None => record.missing.push("The program gives no Part Position distances.".to_owned()),
    }
    match position.table {
        Some(point) => record.push(
            ValueKey::TableAttach,
            Value::Point(point),
            Some(Space::MachineModel),
            post("machineConfiguration.getTableAttachPoint() (job_positionAttach)"),
        ),
        None => record.missing.push(
            "Fusion gives no table attach point (getTableAttachPoint): it gives one only with a machine model."
                .to_owned(),
        ),
    }
    if let Err(why) = &composed.machine {
        record.missing.push(why.clone());
    }
    match &composed.table_origin {
        Ok((at, from)) => {
            record.push(ValueKey::TableOrigin, Value::Point(*at), Some(Space::Bed), from.clone())
        }
        Err(why) => record.missing.push(why.clone()),
    }
    if let Some(point) = position.attach {
        record.push(
            ValueKey::FusionPartAttach,
            Value::Point(point),
            Some(Space::Wcs),
            post("section.getPartAttachPoint()"),
        );
    }
    if let Some(frame) = fusion.fixture_attachment {
        record.push(
            ValueKey::FixtureAttachment,
            Value::Frame(frame),
            Some(Space::Wcs),
            post("section.getFCSOrigin(), getFCSPlane() (job_fixtureAttachment)"),
        );
    }
    record.checks.push(fusion_attach_check(attach, position.distances, fusion.model_plane, position.attach));
    record
}
