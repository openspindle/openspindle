//! The stock a program describes in OpenSpindle's markers, and what a Fusion
//! 360 setup says of itself in OpenSpindle's post's setup and tree markers
//! (`fusion_setup_placement`).

use std::collections::{BTreeMap, HashMap};

use openspindle_machine_contract::primitives::{has_control_character, utf16_length};
use serde::{Deserialize, Serialize};

use openspindle_domain::models::composition::assembly::USE_LIMIT;

/// The length limit of a fixture's name a program gives, above `TEXT_LIMIT`.
const FIXTURE_NAME_LIMIT: usize = 256;
use openspindle_domain::geometry::rotation::Frame3;
use openspindle_domain::operations::operation::SIDECAR_MARKER_BYTES;
use openspindle_domain::primitives::{COORDINATE_LIMIT, Point3, validate_entity_id};
use openspindle_domain::stock::stock::Stock;
use openspindle_nc::gcode::source_lines;
use openspindle_nc::numbers::{parse_number, trim_space};

/// The stock's front-left bottom corner: its X and Y from a stored anchor (its id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockAnchor {
    pub id: String,
    pub offset: [f64; 2],
}

/// Where a program puts its stock, as its markers describe it, in millimetres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockPlacement {
    /// The work origin, the program's zero, from the stock's front-left bottom corner.
    pub work_origin: Option<Point3>,
    /// The stock's front-left bottom corner: its X and Y from a stored anchor (its id).
    pub anchor: Option<StockAnchor>,
}

/// The stock a program describes and where it puts it; with what its Autodesk Fusion setup says of
/// itself, from the setup and tree markers beside the stock markers (`fusion_setup_placement`),
/// which set it up as Fusion has it instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkedStock {
    pub stock: Stock,
    pub placement: StockPlacement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion: Option<FusionSetupPlacement>,
}

/// What a Autodesk Fusion setup says of itself, as OpenSpindle's post writes it in its setup markers
/// and its tree markers (version 1, `fusion_setup_placement`). Lengths in millimetres, along the
/// WCS axes unless said otherwise. Everything is optional: what the program does not say is None,
/// never a default. Fusion's own names for modes and box points are kept as they come.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionSetupPlacement {
    /// The markers' version: 1.
    pub version: Option<u32>,
    pub stock: FusionStock,
    pub part_position: FusionPartPosition,
    pub wcs: FusionWcs,
    /// The design's X, Y and Z axes in the WCS (the post's `getModelPlane()` rows right, up and
    /// forward).
    pub model_plane: Option<[Point3; 3]>,
    /// The setup's model box: its `surfaceX/Y/Z Low/High` parameters, else the post's
    /// `part-lower-*`, `part-upper-*` parameters.
    pub model_box: Option<FusionBounds>,
    /// Which of the two the model box is: "setup" or "post".
    pub model_box_from: Option<String>,
    /// The setup's fixture attachment: its fixture coordinate system's origin and its X, Y and Z
    /// axes (the post's `getFCSOrigin()`, `getFCSPlane()`).
    pub fixture_attachment: Option<FusionFrame>,
    /// The setup as a tree: its stock box, the machine, Part Position and the fixtures.
    pub tree: MarkedTree,
}

/// A frame as a post gives it: an origin and X, Y and Z axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FusionFrame {
    pub origin: Point3,
    pub axes: [Point3; 3],
}

/// The setup's stock, as its parameters say it (its box is the tree's, `TreeStock`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionStock {
    /// The setup's stock mode (`job_stockMode`): "default" (a relative box), "fixedbox",
    /// "relativecylinder", "fixedcylinder", "solid", "previoussetup", …
    pub mode: Option<String>,
    /// A relative stock's offsets from the model (`job_stockOffset*`).
    pub offsets: Option<FusionStockOffsets>,
    /// A cylinder's or tube's diameters.
    pub cylinder: Option<FusionCylinder>,
}

/// A box by its lower and upper corners.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FusionBounds {
    pub lower: Point3,
    pub upper: Point3,
}

/// A relative stock's offsets from the model, as the setup names them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionStockOffsets {
    /// `job_stockOffsetMode` ("simple", …).
    pub mode: Option<String>,
    pub sides: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    pub x_front: Option<f64>,
    pub x_back: Option<f64>,
    pub y_front: Option<f64>,
    pub y_back: Option<f64>,
    pub z_front: Option<f64>,
    pub z_back: Option<f64>,
}

/// A cylinder's or tube's diameters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionCylinder {
    pub diameter: Option<f64>,
    /// A tube's inner diameter.
    pub inner_diameter: Option<f64>,
}

/// How the setup's Part Position names its part attach point (whether it is on, its distances
/// and the table attach point are the tree's, `TreePartPosition`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionPartPosition {
    /// The part attach point's mode (`job_positionReference_origin_mode`): "point",
    /// "modelPoint", "fixturePoint" or "stockPoint".
    pub attach_mode: Option<String>,
    /// Its box point (`job_positionReference_origin_boxPoint`), such as "bottom center".
    pub attach_box_point: Option<String>,
    /// The selected part attach point (`job_positionReference_origin_point`), for the "point"
    /// type.
    pub point: Option<FusionPickedPoint>,
}

/// A Fusion setup as a tree (the tree markers): its stock box, the machine Fusion gave the post,
/// Part Position, and each fixture with the occurrences below it and its joints, as the setup has
/// them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MarkedTree {
    pub stock: Option<TreeStock>,
    pub machine: Option<TreeMachine>,
    pub part_position: Option<TreePartPosition>,
    pub fixtures: Vec<TreeFixture>,
}

/// The stock box (the post's `getWorkpiece()`) in the WCS, and its kind as Fusion tells a post
/// (`stock-type`: "box", "cylinder", "tube" or "custom").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeStock {
    pub kind: Option<String>,
    pub bounds: FusionBounds,
}

/// The machine model Fusion gave the post: its description, else its vendor and model ("Makera Z1 3 axis"), which the
/// machine's model is found by, its vendor and its model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeMachine {
    pub name: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
}

/// The setup's Part Position: whether it is on (`job_position`), the machine model's table attach
/// point in its coordinates (`getTableAttachPoint()`), the distances along the table's axes
/// (`job_positionX/Y/ZOffset`), and Fusion's own part attach point in the WCS
/// (`getPartAttachPoint()`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TreePartPosition {
    pub enabled: Option<bool>,
    pub table: Option<Point3>,
    pub distances: Option<Point3>,
    pub attach: Option<Point3>,
}

/// A fixture of the setup: its occurrence's name (the id the add-in gives it), its component's
/// name (None for a body of the design's own component), its frame in the WCS, the occurrences
/// below it, parents first, and its joints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeFixture {
    pub id: String,
    pub component: Option<String>,
    pub frame: Frame3,
    pub nodes: Vec<TreeNode>,
    pub joints: Vec<TreeJoint>,
}

impl TreeFixture {
    /// The name the library's model of it is found by: its component's, else its occurrence's.
    pub fn name(&self) -> &str {
        self.component.as_deref().unwrap_or(&self.id)
    }

    /// The occurrence at `path` below it.
    pub fn node(&self, path: &[String]) -> Option<&TreeNode> {
        self.nodes.iter().find(|node| node.path == path)
    }
}

/// An occurrence below a fixture, by the ids from the fixture down to it: its component's name,
/// whether it is shown, and its frame in its parent's as the setup's manufacture model has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    pub path: Vec<String>,
    pub name: String,
    pub visible: bool,
    pub frame: Frame3,
}

/// How a joint of a fixture moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TreeJointKind {
    Rigid,
    Prismatic,
    Revolute,
    /// A motion OpenSpindle has no joint for.
    Unsupported,
}

/// A joint between two occurrences of a fixture (an empty path: the fixture itself): how `one`
/// moves relative to `two`, along or about `axis_one` (a unit vector in `one`'s frame), within
/// `min` and `max` (None: unlimited), and where it is now (`value`), mm or degrees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeJoint {
    pub name: String,
    pub kind: TreeJointKind,
    pub one: Vec<String>,
    pub two: Vec<String>,
    pub axis_one: Option<Point3>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub value: Option<f64>,
}

/// The setup's WCS: what its origin is and how it is turned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FusionWcs {
    /// `wcs_origin_mode`: "modelOrigin", "point", "stockPoint", "modelPoint", …
    pub origin_mode: Option<String>,
    /// `wcs_origin_boxPoint`, such as "top 1".
    pub origin_box_point: Option<String>,
    /// The point picked as the origin (`wcs_origin_point`).
    pub origin_point: Option<FusionPickedPoint>,
    /// `wcs_orientation_mode`: "modelOrientation", "axesZX", "coordinateSystem", …
    pub orientation_mode: Option<String>,
    /// The work offset (`job_workOffset`, the post's `section.workOffset`): 0 and 1 are G54.
    pub work_offset: Option<i64>,
}

/// A point picked in Fusion: what it is ("vertex", "edge", "sketchPoint",
/// "constructionPoint") and where, in the WCS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FusionPickedPoint {
    pub kind: Option<String>,
    pub point: Point3,
}

const PREFIX: &str = ";@OPENSPINDLE|";

/// A marker's values by key; a key given twice keeps its last value.
type Values = BTreeMap<String, String>;

/// Where `text.slice(0, PREFIX.length)` ends, in bytes: after as many UTF-16 units as the
/// prefix has.
fn prefix_end(text: &str) -> usize {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        if units >= PREFIX.len() {
            return index;
        }
        units += character.len_utf16();
    }
    text.len()
}

/// The longest marker line read, in UTF-16 units.
const MARKER_LIMIT: usize = 4096;

/// Where a marker line's type starts: after its prefix (`;@OPENSPINDLE|`, in any case), trimmed;
/// None for a line that is no marker.
fn marker_start(line: &str) -> Option<(&str, usize)> {
    let text = trim_space(line);
    if !text.starts_with(";@") || utf16_length(text) > MARKER_LIMIT {
        return None;
    }
    // The prefix's length in UTF-16 units, upper-cased as JavaScript's `toUpperCase` does.
    let head = prefix_end(text);
    (text[..head].to_uppercase() == PREFIX).then_some((text, head))
}

/// The most marker lines a program keeps from outside its NC; the most bytes they hold is the
/// operation's (`SIDECAR_MARKER_BYTES`).
pub const SIDECAR_MARKER_LINES: usize = 512;

/// The markers in a text that came with a program outside its NC, such as the sidecar
/// OpenSpindle's Autodesk Fusion post writes beside it: its lines that are markers, trimmed, one a
/// line, up to `SIDECAR_MARKER_LINES` of them and `SIDECAR_MARKER_BYTES`; None without one.
pub fn sidecar_markers(text: &str) -> Option<String> {
    let lines = source_lines(text);
    let mut kept = String::new();
    let markers = lines.iter().filter_map(|line| marker_start(line)).map(|(text, _)| text);
    for line in markers.take(SIDECAR_MARKER_LINES) {
        if kept.len() + line.len() + 1 > SIDECAR_MARKER_BYTES {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    (!kept.is_empty()).then_some(kept)
}

/// A program's lines as its markers are read: its NC's, then the markers that came with it
/// outside its NC (`sidecar_markers`), as if they ended it. Markers in the NC come first, so
/// they count where both have one of a kind.
pub fn marker_lines(nc: &str, markers: Option<&str>) -> Vec<String> {
    let mut lines = source_lines(nc);
    if let Some(markers) = markers {
        lines.extend(source_lines(markers).into_iter().filter(|line| marker_start(line).is_some()));
    }
    lines
}

/// OpenSpindle's markers (`;@OPENSPINDLE|TYPE|key=value|…`) by their type, in program order.
fn markers(lines: &[String]) -> HashMap<String, Vec<Values>> {
    let mut found: HashMap<String, Vec<Values>> = HashMap::new();
    for line in lines {
        let Some((text, head)) = marker_start(line) else { continue };
        let mut parts = text[head..].split('|');
        let kind = parts.next().unwrap_or_default();
        let mut values = Values::new();
        for entry in parts {
            if let Some(equals) = entry.find('=').filter(|equals| *equals > 0) {
                values.insert(entry[..equals].to_owned(), entry[equals + 1..].to_owned());
            }
        }
        // JavaScript's `toUpperCase`, which also folds letters outside ASCII.
        found.entry(kind.to_uppercase()).or_default().push(values);
    }
    found
}

/// A marker's value as a coordinate; None when it is not one.
fn coordinate(value: Option<&String>) -> Option<f64> {
    let value = value?;
    if trim_space(value).is_empty() {
        return None;
    }
    let number = parse_number(value);
    (number.is_finite() && number.abs() <= COORDINATE_LIMIT).then_some(number)
}

fn work_origin(values: Option<&Values>) -> Option<Point3> {
    let values = values?;
    Some([coordinate(values.get("x"))?, coordinate(values.get("y"))?, coordinate(values.get("z"))?])
}

fn anchor(values: Option<&Values>) -> Option<StockAnchor> {
    let values = values?;
    let id = values.get("relative_to")?;
    let x = coordinate(values.get("x"))?;
    let y = coordinate(values.get("y"))?;
    validate_entity_id(id).ok()?;
    Some(StockAnchor { id: id.clone(), offset: [x, y] })
}

/// A marker's name, trimmed; None for none, a longer one than a fixture's, or one with control
/// characters.
fn marker_name<'a>(values: &'a Values, key: &str) -> Option<&'a str> {
    let name = values.get(key).map(|name| trim_space(name)).unwrap_or_default();
    (!name.is_empty() && utf16_length(name) <= FIXTURE_NAME_LIMIT && !has_control_character(name))
        .then_some(name)
}

/// A marker's frame: its `o`, `x`, `y` and `z` entries, which must make a frame that only turns
/// and moves; None without them.
fn marked_frame(values: &Values) -> Option<Frame3> {
    let vector = |prefix: &str| {
        let axis = |name: &str| coordinate(values.get(&format!("{prefix}{name}")));
        Some([axis("x")?, axis("y")?, axis("z")?])
    };
    let frame = Frame3 { origin: vector("o")?, x: vector("x")?, y: vector("y")?, z: vector("z")? };
    frame.is_rigid().then_some(frame)
}

/// A path's name with its "%" escapes undone; None for a malformed escape.
fn decoded(name: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digits = [rest.next()?, rest.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

/// Whether a name is fit for a fixture's model: not empty, short, without control characters.
fn marker_name_text(name: &str) -> bool {
    !trim_space(name).is_empty() && utf16_length(name) <= FIXTURE_NAME_LIMIT && !has_control_character(name)
}

/// The most occurrences below a fixture of a setup's tree, and the most joints it has (the
/// add-in's limit).
const TREE_NODE_LIMIT: usize = 64;

/// The ids from a fixture to one of its occurrences (`key`, the ids joined by "/", each with "%",
/// "/", "|" and control characters as "%" and two hexadecimal digits); empty for the fixture
/// itself or none. None for one that does not read.
fn tree_path(values: &Values, key: &str) -> Option<Vec<String>> {
    match values.get(key).map(String::as_str) {
        None | Some("") => Some(Vec::new()),
        Some(path) => {
            path.split('/').map(|name| decoded(name).filter(|name| marker_name_text(name))).collect()
        }
    }
}

/// A fixture's tree: its `TREE_FIXTURE` marker, the `TREE_NODE` markers of its id below it and
/// its `TREE_JOINT` markers. None for a marker without an id or a frame.
fn tree_fixture(values: &Values, nodes: &[&Values], joints: &[&Values]) -> Option<TreeFixture> {
    let id = marker_name(values, "id")?;
    let mine = |other: &&&Values| marker_name(other, "fixture") == Some(id);
    let nodes = nodes
        .iter()
        .filter(mine)
        .filter_map(|node| {
            Some(TreeNode {
                path: tree_path(node, "path").filter(|path| !path.is_empty())?,
                name: marker_name(node, "name")?.to_owned(),
                visible: setup_switch(node, "visible").unwrap_or(true),
                frame: marked_frame(node)?,
            })
        })
        .take(TREE_NODE_LIMIT)
        .collect();
    let joints = joints
        .iter()
        .filter(mine)
        .filter_map(|joint| {
            let kind = match trim_space(joint.get("kind")?) {
                "rigid" => TreeJointKind::Rigid,
                "prismatic" => TreeJointKind::Prismatic,
                "revolute" => TreeJointKind::Revolute,
                "unsupported" => TreeJointKind::Unsupported,
                _ => return None,
            };
            Some(TreeJoint {
                name: marker_name(joint, "name").unwrap_or_default().to_owned(),
                kind,
                one: tree_path(joint, "one")?,
                two: tree_path(joint, "two")?,
                axis_one: setup_point(joint, "axis_one_"),
                min: coordinate(joint.get("min")),
                max: coordinate(joint.get("max")),
                value: coordinate(joint.get("value")),
            })
        })
        .take(TREE_NODE_LIMIT)
        .collect();
    Some(TreeFixture {
        id: id.to_owned(),
        component: marker_name(values, "component").map(str::to_owned),
        frame: marked_frame(values)?,
        nodes,
        joints,
    })
}

/// A Fusion setup as a tree, from the tree markers (version 1) OpenSpindle's post writes after
/// its setup markers, in millimetres, frames as `marked_frame` reads them, paths as `tree_path`:
/// - `;@OPENSPINDLE|TREE_STOCK|v=1|kind=…|x_low=…|y_low=…|z_low=…|x_high=…|y_high=…|z_high=…`:
///   the stock box in the WCS;
/// - `;@OPENSPINDLE|TREE_MACHINE|v=1|name=…|vendor=…|model=…`: the machine model Fusion gave;
/// - `;@OPENSPINDLE|TREE_PART_POSITION|v=1|enabled=0|1|table_x=…|…|distance_x=…|…|attach_x=…|…`;
/// - `;@OPENSPINDLE|TREE_FIXTURE|v=1|id=…|component=…|<frame>`: each fixture, its frame in the WCS;
/// - `;@OPENSPINDLE|TREE_NODE|v=1|fixture=…|path=…|name=…|visible=0|1|<frame>`: each occurrence
///   below a fixture, its frame in its parent's;
/// - `;@OPENSPINDLE|TREE_JOINT|v=1|fixture=…|name=…|kind=…|one=…|two=…|axis_one_x=…|…|min=…|
///   max=…|value=…`: each joint of a fixture.
///
/// The first marker of each single kind counts; a marker that does not read is left out.
fn marked_tree(found: &HashMap<String, Vec<Values>>) -> MarkedTree {
    let first = |kind: &str| setup_marker(found, kind);
    let stock = first("TREE_STOCK")
        .and_then(|values| Some(TreeStock { kind: setup_text(values, "kind"), bounds: setup_box(values)? }));
    let machine = first("TREE_MACHINE").and_then(|values| {
        let (vendor, model) = (setup_text(values, "vendor"), setup_text(values, "model"));
        // A cascading post gets no description: the machine is then its vendor and model, as
        // Fusion's machine library names it ("Makera" "Z1 3 axis").
        let joined =
            vendor.as_deref().zip(model.as_deref()).map(|(vendor, model)| format!("{vendor} {model}"));
        Some(TreeMachine { name: setup_text(values, "name").or(joined)?, vendor, model })
    });
    let part_position = first("TREE_PART_POSITION").map(|values| TreePartPosition {
        enabled: setup_switch(values, "enabled"),
        table: setup_point(values, "table_"),
        distances: setup_point(values, "distance_"),
        attach: setup_point(values, "attach_"),
    });
    let nodes = setup_markers(found, "TREE_NODE");
    let joints = setup_markers(found, "TREE_JOINT");
    let fixtures = setup_markers(found, "TREE_FIXTURE")
        .into_iter()
        .filter_map(|values| tree_fixture(values, &nodes, &joints))
        .take(USE_LIMIT)
        .collect();
    MarkedTree { stock, machine, part_position, fixtures }
}

/// The stock a `STOCK` marker describes, of the program `file_name`: its size alone, with its own
/// id, which no library stock has.
fn stock_of(size: &Values, file_name: &str) -> Stock {
    Stock::unspecified(
        &format!("source-{file_name}"),
        [number(size, "width"), number(size, "depth"), number(size, "height")],
    )
}

/// Whether a program's markers (`lines`, as `marker_lines` gives them) describe its stock, as
/// `marked_stock` reads it.
pub fn has_stock_markers(lines: &[String]) -> bool {
    markers(lines)
        .get("STOCK")
        .and_then(|list| list.first())
        .is_some_and(|size| stock_of(size, "").validate().is_ok())
}

/// A marker value as `Number` reads it; NaN when the marker has none.
fn number(values: &Values, key: &str) -> f64 {
    values.get(key).map_or(f64::NAN, |value| parse_number(value))
}

/// The stock a program describes in OpenSpindle's markers, as the Makera Z1 post for Autodesk Fusion
/// writes them, in millimetres, on `fallback`'s other properties:
/// - `;@OPENSPINDLE|STOCK|width=…|depth=…|height=…`, its size along X, Y and Z;
/// - `;@OPENSPINDLE|WORK_ORIGIN|x=…|y=…|z=…`, the program's zero from its front-left bottom corner;
/// - `;@OPENSPINDLE|STOCK_ANCHOR|relative_to=…|x=…|y=…`, that corner's X and Y from a stored anchor.
///
/// With them, what its Fusion setup says (`fusion_setup_placement`). None without a stock marker,
/// or with one that does not make a valid stock. A work origin or anchor marker that does not
/// read as one is left out.
pub fn marked_stock(lines: &[String], file_name: &str) -> Option<MarkedStock> {
    let found = markers(lines);
    let first = |kind: &str| found.get(kind).and_then(|list| list.first());
    let stock = stock_of(first("STOCK")?, file_name);
    stock.validate().ok()?;
    Some(MarkedStock {
        stock,
        placement: StockPlacement {
            work_origin: work_origin(first("WORK_ORIGIN")),
            anchor: anchor(first("STOCK_ANCHOR")),
        },
        fusion: fusion_setup_placement(lines),
    })
}

/// The setup and tree markers' version this reads; a marker of another version is left out.
const SETUP_VERSION: &str = "1";

/// The setup and tree markers' kinds.
const SETUP_KINDS: [&str; 16] = [
    "SETUP_STOCK",
    "SETUP_STOCK_OFFSETS",
    "SETUP_STOCK_CYLINDER",
    "SETUP_PART_POSITION",
    "SETUP_PART_POINT",
    "SETUP_MODEL_PLANE",
    "SETUP_MODEL_BOX",
    "SETUP_FIXTURE_ATTACHMENT",
    "SETUP_WCS",
    "SETUP_WCS_POINT",
    "TREE_STOCK",
    "TREE_MACHINE",
    "TREE_PART_POSITION",
    "TREE_FIXTURE",
    "TREE_NODE",
    "TREE_JOINT",
];

/// The longest text a setup marker's value may be, in UTF-16 units.
const SETUP_TEXT_LIMIT: usize = 100;

/// The setup or tree markers of a kind in the version this reads.
fn setup_markers<'a>(found: &'a HashMap<String, Vec<Values>>, kind: &str) -> Vec<&'a Values> {
    found.get(kind).map_or_else(Vec::new, |list| {
        list.iter()
            .filter(|values| values.get("v").is_some_and(|version| trim_space(version) == SETUP_VERSION))
            .collect()
    })
}

/// The first setup or tree marker of a kind in the version this reads.
fn setup_marker<'a>(found: &'a HashMap<String, Vec<Values>>, kind: &str) -> Option<&'a Values> {
    setup_markers(found, kind).into_iter().next()
}

/// A setup marker's text value: trimmed, short and without control characters; None for any
/// other.
fn setup_text(values: &Values, key: &str) -> Option<String> {
    let text = trim_space(values.get(key)?);
    (!text.is_empty() && utf16_length(text) <= SETUP_TEXT_LIMIT && !has_control_character(text))
        .then(|| text.to_owned())
}

/// A setup marker's switch: "1" or "true", "0" or "false".
fn setup_switch(values: &Values, key: &str) -> Option<bool> {
    match trim_space(values.get(key)?) {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

/// A setup marker's whole number.
fn setup_integer(values: &Values, key: &str) -> Option<i64> {
    let number = coordinate(values.get(key))?;
    // A whole number within the coordinate limit: the cast is exact.
    (number.fract() == 0.0).then_some(number as i64)
}

/// A setup marker's point: its `{prefix}x`, `{prefix}y` and `{prefix}z`, all three or none.
fn setup_point(values: &Values, prefix: &str) -> Option<Point3> {
    let axis = |name: &str| coordinate(values.get(&format!("{prefix}{name}")));
    Some([axis("x")?, axis("y")?, axis("z")?])
}

/// What a Autodesk Fusion setup says of itself, from the setup markers (version 1) OpenSpindle's post
/// writes after its stock markers, in millimetres along the WCS axes unless said otherwise, and
/// its tree markers after them (`marked_tree`). Each marker and each of its values is optional;
/// one that does not read is left out, never defaulted:
/// - `;@OPENSPINDLE|SETUP_STOCK|v=1|mode=…`: the setup's `job_stockMode`;
/// - `;@OPENSPINDLE|SETUP_STOCK_OFFSETS|v=1|mode=…|sides=…|top=…|bottom=…|x_front=…|x_back=…|
///   y_front=…|y_back=…|z_front=…|z_back=…`: a relative stock's offsets;
/// - `;@OPENSPINDLE|SETUP_STOCK_CYLINDER|v=1|diameter=…|inner_diameter=…`;
/// - `;@OPENSPINDLE|SETUP_PART_POSITION|v=1|attach_mode=…|attach_box_point=…`: how Part Position
///   names its part attach point;
/// - `;@OPENSPINDLE|SETUP_PART_POINT|v=1|kind=…|x=…|y=…|z=…`: the selected part attach point;
/// - `;@OPENSPINDLE|SETUP_MODEL_PLANE|v=1|rx=…|…|fz=…`: the design's axes in the WCS;
/// - `;@OPENSPINDLE|SETUP_MODEL_BOX|v=1|from=…|x_low=…|…|z_high=…`;
/// - `;@OPENSPINDLE|SETUP_FIXTURE_ATTACHMENT|v=1|x=…|y=…|z=…|xx=…|…|zz=…`;
/// - `;@OPENSPINDLE|SETUP_WCS|v=1|origin_mode=…|origin_box_point=…|orientation_mode=…|
///   work_offset=…`;
/// - `;@OPENSPINDLE|SETUP_WCS_POINT|v=1|kind=…|x=…|y=…|z=…`: the point picked as the origin.
///
/// The first marker of each kind counts. None without a setup or tree marker of this version, as
/// in a program from a post before them; its stock markers still read (`marked_stock`).
pub fn fusion_setup_placement(lines: &[String]) -> Option<FusionSetupPlacement> {
    let found = markers(lines);
    if !SETUP_KINDS.iter().any(|kind| setup_marker(&found, kind).is_some()) {
        return None;
    }
    let first = |kind: &str| setup_marker(&found, kind);
    let mut stock = FusionStock::default();
    if let Some(values) = first("SETUP_STOCK") {
        stock.mode = setup_text(values, "mode");
    }
    if let Some(values) = first("SETUP_STOCK_OFFSETS") {
        let length = |key: &str| coordinate(values.get(key));
        let offsets = FusionStockOffsets {
            mode: setup_text(values, "mode"),
            sides: length("sides"),
            top: length("top"),
            bottom: length("bottom"),
            x_front: length("x_front"),
            x_back: length("x_back"),
            y_front: length("y_front"),
            y_back: length("y_back"),
            z_front: length("z_front"),
            z_back: length("z_back"),
        };
        stock.offsets = (offsets != FusionStockOffsets::default()).then_some(offsets);
    }
    if let Some(values) = first("SETUP_STOCK_CYLINDER") {
        let cylinder = FusionCylinder {
            diameter: coordinate(values.get("diameter")),
            inner_diameter: coordinate(values.get("inner_diameter")),
        };
        stock.cylinder = (cylinder != FusionCylinder::default()).then_some(cylinder);
    }
    let mut part_position = FusionPartPosition::default();
    if let Some(values) = first("SETUP_PART_POSITION") {
        part_position.attach_mode = setup_text(values, "attach_mode");
        part_position.attach_box_point = setup_text(values, "attach_box_point");
    }
    part_position.point = first("SETUP_PART_POINT").and_then(|values| {
        setup_point(values, "").map(|point| FusionPickedPoint { kind: setup_text(values, "kind"), point })
    });
    let mut wcs = FusionWcs::default();
    if let Some(values) = first("SETUP_WCS") {
        wcs.origin_mode = setup_text(values, "origin_mode");
        wcs.origin_box_point = setup_text(values, "origin_box_point");
        wcs.orientation_mode = setup_text(values, "orientation_mode");
        wcs.work_offset = setup_integer(values, "work_offset");
    }
    wcs.origin_point = first("SETUP_WCS_POINT").and_then(|values| {
        setup_point(values, "").map(|point| FusionPickedPoint { kind: setup_text(values, "kind"), point })
    });
    let model_plane = first("SETUP_MODEL_PLANE").and_then(|values| {
        Some([setup_point(values, "r")?, setup_point(values, "u")?, setup_point(values, "f")?])
    });
    let fixture_attachment = first("SETUP_FIXTURE_ATTACHMENT").and_then(|values| {
        Some(FusionFrame {
            origin: setup_point(values, "")?,
            axes: [setup_point(values, "x")?, setup_point(values, "y")?, setup_point(values, "z")?],
        })
    });
    let placement = FusionSetupPlacement {
        version: Some(1),
        stock,
        part_position,
        wcs,
        model_plane,
        model_box: first("SETUP_MODEL_BOX").and_then(setup_box),
        model_box_from: first("SETUP_MODEL_BOX").and_then(|values| setup_text(values, "from")),
        fixture_attachment,
        tree: marked_tree(&found),
    };
    log::debug!("Fusion setup markers read: {placement:?}");
    Some(placement)
}

/// A setup marker's box: its `x_low`…`z_high`, all six, the lower corner below the upper on every
/// axis; an empty box is none.
fn setup_box(values: &Values) -> Option<FusionBounds> {
    let lower = [values.get("x_low"), values.get("y_low"), values.get("z_low")].map(coordinate);
    let upper = [values.get("x_high"), values.get("y_high"), values.get("z_high")].map(coordinate);
    match (lower, upper) {
        ([Some(x0), Some(y0), Some(z0)], [Some(x1), Some(y1), Some(z1)]) if x0 < x1 && y0 < y1 && z0 < z1 => {
            Some(FusionBounds { lower: [x0, y0, z0], upper: [x1, y1, z1] })
        }
        _ => None,
    }
}
