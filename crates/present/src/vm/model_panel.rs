//! The panel of a model, wherever it shows: a model on its page and a model it is made of, and a
//! use of one in a setup (the machine, a fixture, the stock, the part, a model they are made of).
//! The same fields in the same order for each: its name, what it is for, its material, a box's
//! size, its joint in its parent (or the constraints an occurrence is placed by), and the flags that mean
//! something for it.

use super::{ActionVm, AxesFieldVm, FieldVm, NumberFieldVm, SelectFieldVm, ToggleVm};

/// A model's panel. Each field is there where it means something for the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPanelVm {
    /// What its controls are kept by.
    pub key: String,
    /// The panel's title: its name.
    pub title: String,
    /// What the setup cannot place of it, each said.
    pub problems: Vec<String>,
    /// "Name"; it, and the model's own fields after it, are readings for a model that comes with
    /// the app.
    pub name: Option<FieldVm>,
    /// "Categories": Machine, Fixture; a model of the library's own.
    pub categories: Option<FieldVm>,
    /// "Appearance", its select with each material's swatch: how it is drawn.
    pub material: Option<FieldVm>,
    /// "Physical Material": what the stock is made of ("Wood", "Aluminum 6061").
    pub physical_material: Option<FieldVm>,
    /// "Size": a box's X, Y and Z, mm.
    pub size: Option<FieldVm>,
    pub joint: Option<JointFieldsVm>,
    /// An occurrence placed by constraints, in place of a joint.
    pub constraints: Option<ConstraintsVm>,
    /// An occurrence's flags: Suppressed, Sacrificial.
    pub flags: Vec<ToggleVm>,
}

/// A checklist after its label: each box tags it, or takes the tag off.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckListVm {
    pub label: &'static str,
    pub items: Vec<ToggleVm>,
}

/// "Joint": how it is joined to its parent, as Autodesk Fusion's Joint has it: its type, the
/// points it joins for an occurrence, its offset and angle, a Slider's or Revolute's axis and limits, and
/// where an occurrence holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct JointFieldsVm {
    /// "Joint".
    pub legend: &'static str,
    /// "Type": Rigid, Slider or Revolute; an occurrence's is Rigid, or none while constraints place it.
    /// None where only its position is the occurrence's to say (a model the library does not have).
    pub kind: Option<FieldVm>,
    /// "To": the other model's point an occurrence is joined to.
    pub to: Option<PointChoiceVm>,
    /// "From": its own point joined there.
    pub from: Option<SelectFieldVm>,
    /// "Offset": X, Y and Z, mm.
    pub offset: Option<FieldVm>,
    /// "Angle": X, Y and Z, degrees.
    pub angle: Option<FieldVm>,
    /// "Axis": a Slider's or Revolute's, +X … −Z in its own axes.
    pub axis: Option<FieldVm>,
    /// "Minimum" and "Maximum", mm or degrees.
    pub range: Vec<FieldVm>,
    /// "Position": where an occurrence holds a Slider or Revolute of its model (a vise's jaw).
    pub position: Option<JointPositionVm>,
}

/// Where an occurrence holds a jointed model: at a value, clamping the stock, or in contact with a
/// point; how far that is at the row's end while it is not a value.
#[derive(Clone, Debug, PartialEq)]
pub struct JointPositionVm {
    /// "Position": Value, Clamp Stock or Contact, its limits in the hint.
    pub mode: SelectFieldVm,
    /// The number, mm or degrees, while it is a value, within the joint's limits.
    pub value: Option<NumberFieldVm>,
    /// "Contact": the point it is in contact with.
    pub contact: Option<PointChoiceVm>,
    /// How far it is: "40.000 mm".
    pub resolved: String,
}

/// "Constraints": the constraints an occurrence is placed by, adding one, and where it is along what they
/// leave free.
#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintsVm {
    /// "Constraints".
    pub legend: &'static str,
    pub constraints: Vec<ConstraintVm>,
    /// "Add Constraint": the other model's point a new constraint is with.
    pub add: PointChoiceVm,
    /// "Offset": X and Y mm along what they leave free.
    pub free: Option<AxesFieldVm>,
    /// "Angle": about Z, degrees.
    pub angle: Option<AxesFieldVm>,
}

/// One constraint of an occurrence: its type, its own point and the other's, and Remove.
#[derive(Clone, Debug, PartialEq)]
pub struct ConstraintVm {
    /// "Constraint": Coplanar, Concentric, Coincident.
    pub kind: SelectFieldVm,
    /// "Datum", of a coplanar constraint: Primary, Secondary.
    pub datum: Option<SelectFieldVm>,
    /// "From": its own point.
    pub own: SelectFieldVm,
    /// "To": the other model's point.
    pub other: PointChoiceVm,
    pub remove: ActionVm,
}

/// A point of another model: chosen from the setup's points, or picked in the 3D view.
#[derive(Clone, Debug, PartialEq)]
pub struct PointChoiceVm {
    pub select: SelectFieldVm,
    pub pick: ActionVm,
}
