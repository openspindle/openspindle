//! An occurrence's side of its model panel (`model_panel`): its name, the relation that places it as the
//! panel's Joint (a Rigid joint from its own point to another model's point, with an offset and an
//! angle) or its Constraints (each with its own point and the other's, and where it is along what
//! they leave free), and where it holds each jointed part of its model: at a value, clamping the
//! stock, or in contact with a point. The same for any occurrence of any model; the other's points are
//! chosen from the setup's or picked in the 3D view, and every change is one edit of the occurrence
//! (`Edit::Occurrence`).

use openspindle_app::{AppState, PickMode, RelationSlot};
use openspindle_ports::composition::{
    Constraint, ConstraintKind, Datum, Entity, Frame3, GeometryRef, JointMotion, JointState, NodeOutline,
    OccurrenceEdit, OwnRef, Relation, vec3,
};
use openspindle_ports::{Axis, SetupOutline};

use super::action;
use super::model_panel::{JOINT, axes_field};
use super::picking::button;
use super::prepare_tree::occurrence_edit;
use crate::format::{axis_letter, measurement};
use crate::vm::{
    ActionVm, ConstraintVm, ConstraintsVm, FieldKindVm, FieldVm, JointFieldsVm, JointPositionVm, JointTarget,
    NumberFieldVm, NumberTarget, PointChoiceVm, RelationField, RelationTarget, SelectFieldVm, TextFieldVm,
};

/// What the panel of the occurrence `member` of `setup` edits it with.
pub(super) struct Relating<'a> {
    pub state: &'a AppState,
    pub setup: &'a SetupOutline,
    /// The occurrence's root node.
    pub member: &'a NodeOutline,
}

impl Relating<'_> {
    fn locked(&self) -> Option<String> {
        self.member.grounded.then(|| format!("{} is grounded. Unground it to move it.", self.member.name))
    }

    /// An option that mounts the occurrence by `relation`.
    fn mount(&self, label: impl Into<String>, relation: Relation) -> ActionVm {
        let edit = OccurrenceEdit::Mount { id: self.member.node.occurrence.clone(), relation };
        action(self.state, label, occurrence_edit(&self.setup.id, edit)).refused_for(self.locked())
    }

    /// Its own points: its Origin, its body's faces, edges and vertices, and the named
    /// points of its model's parts.
    fn own_points(&self) -> Vec<(OwnRef, String)> {
        fn walk(node: &NodeOutline, out: &mut Vec<(OwnRef, String)>) {
            for held in &node.points {
                let point = OwnRef::new(node.node.node.clone(), Entity::point(&held.point.id));
                let name = match node.node.node.is_root() {
                    true => held.point.name.clone(),
                    false => format!("{}: {}", node.name, held.point.name),
                };
                out.push((point, name));
            }
            for child in node.children.iter().filter(|child| child.node.occurrence == node.node.occurrence) {
                walk(child, out);
            }
        }
        let mut points = vec![(OwnRef::default(), "Origin".to_owned())];
        // Its body's entities, named as the body names them without the model's name.
        let prefix = format!("{}: ", self.member.name);
        points.extend(self.member.body_points().into_iter().map(|held| {
            let name = held.name.strip_prefix(&prefix).unwrap_or(&held.name).to_owned();
            (OwnRef::new(self.member.node.node.clone(), held.point.entity), name)
        }));
        walk(self.member, &mut points);
        points
    }

    /// A select of its own points, `chosen` shown, each option the relation `with` makes of it.
    fn own_select(&self, label: &str, chosen: &OwnRef, with: impl Fn(OwnRef) -> Relation) -> SelectFieldVm {
        let options = self
            .own_points()
            .into_iter()
            .map(|(point, name)| (point == *chosen, self.mount(name, with(point))))
            .collect();
        SelectFieldVm::marked(label, options)
    }

    /// The other models' points to choose from, `chosen` shown (listed even where the setup no
    /// longer has it), each option the relation `with` makes of it; and Pick for `slot`.
    fn point_choice(
        &self,
        label: &str,
        chosen: &GeometryRef,
        slot: RelationSlot,
        with: impl Fn(GeometryRef) -> Relation,
    ) -> PointChoiceVm {
        let points = self.setup.relation_points(&self.member.node.occurrence);
        let mut options: Vec<(bool, ActionVm)> = points
            .into_iter()
            .map(|point| (point.point == *chosen, self.mount(point.name, with(point.point))))
            .collect();
        if !options.iter().any(|(chosen, _)| *chosen) {
            options.insert(0, (true, self.mount(chosen.to_string(), with(chosen.clone()))));
        }
        let mode = PickMode::UsePoint {
            setup: self.setup.id.clone(),
            id: self.member.node.occurrence.clone(),
            slot,
        };
        PointChoiceVm {
            select: SelectFieldVm::marked(label, options),
            pick: button(self.state, mode, "Pick in the 3D view", self.locked().as_deref()),
        }
    }

    fn number(
        &self,
        label: &str,
        value: f64,
        unit: &str,
        relation: &Relation,
        field: RelationField,
    ) -> NumberFieldVm {
        let target = RelationTarget {
            setup: self.setup.id.clone(),
            id: self.member.node.occurrence.clone(),
            relation: relation.clone(),
            field,
        };
        NumberFieldVm::new(label, Some(value), NumberTarget::Relation(Box::new(target)))
            .with_unit(Some(unit))
            .locked(self.locked())
    }

    /// Its Name, renamed in the setup.
    pub(super) fn name(&self, node: &NodeOutline) -> TextFieldVm {
        TextFieldVm::use_name(self.setup.id.clone(), node.node.occurrence.clone(), node.name.clone())
    }

    /// Where its relation places it: a Rigid joint from its own point to another model's point, or
    /// the constraints that place it. None for the machine.
    pub(super) fn placement(&self) -> (Option<JointFieldsVm>, Option<ConstraintsVm>) {
        let Some(relation) = self.member.relation.as_ref() else { return (None, None) };
        let kind = SelectFieldVm::marked("Type", vec![(true, self.mount("Rigid", relation.clone()))]);
        let joint = JointFieldsVm {
            legend: JOINT,
            kind: Some(FieldVm::new(FieldKindVm::Select(kind))),
            to: None,
            from: None,
            offset: None,
            angle: None,
            axis: None,
            range: Vec::new(),
            position: None,
        };
        match relation {
            Relation::Joint { to: on, origin: by, offset } => {
                let placed_with =
                    |on: GeometryRef, by: OwnRef| Relation::Joint { to: on, origin: by, offset: *offset };
                // A new To puts it on that point: its angle stays, its offset goes.
                let placed_on = |on: GeometryRef| Relation::Joint {
                    to: on,
                    origin: by.clone(),
                    offset: Frame3 { origin: [0.0; 3], ..*offset },
                };
                let axes = |label: &str, value: [f64; 3], unit: &str, field: fn(usize) -> RelationField| {
                    let fields = [Axis::X, Axis::Y, Axis::Z]
                        .map(|axis| {
                            let index = axis.index();
                            let letter = axis_letter(axis);
                            self.number(
                                &format!("{label} {letter}"),
                                value[index],
                                unit,
                                relation,
                                field(index),
                            )
                            .with_key(letter)
                            .with_axis(Some(axis))
                        })
                        .to_vec();
                    axes_field(label, fields)
                };
                let joint = JointFieldsVm {
                    to: Some(self.point_choice("To", on, RelationSlot::On, placed_on)),
                    from: Some(self.own_select("From", by, |by| placed_with(on.clone(), by))),
                    offset: Some(FieldVm::new(FieldKindVm::Axes(axes(
                        "Offset",
                        offset.origin,
                        "mm",
                        RelationField::Offset,
                    )))),
                    angle: Some(FieldVm::new(FieldKindVm::Axes(axes(
                        "Angle",
                        offset.euler_angles(),
                        "°",
                        RelationField::Angle,
                    )))),
                    ..joint
                };
                (Some(joint), None)
            }
            Relation::Constrained { constraints: mates, dof_offset: free } => {
                (None, Some(self.constraints(relation, mates, free)))
            }
        }
    }

    /// "Constraints": each of `constraints` (its type, its own point, the other's and Remove), adding
    /// one, and where it is along what they leave free.
    fn constraints(&self, relation: &Relation, mates: &[Constraint], free: &Frame3) -> ConstraintsVm {
        let with_mates =
            |mates: Vec<Constraint>| Relation::Constrained { constraints: mates, dof_offset: *free };
        let replaced = |index: usize, mate: Constraint| {
            let mut next = mates.to_vec();
            next[index] = mate;
            with_mates(next)
        };
        let constraints = mates
            .iter()
            .enumerate()
            .map(|(index, mate)| {
                let (own, other) = (mate.own().clone(), mate.other().clone());
                let kind_option = |label: &str, kind: ConstraintKind| {
                    let relation = replaced(index, Constraint::of(kind, own.clone(), other.clone()));
                    let chosen = match (mate.kind(), kind) {
                        (ConstraintKind::Coplanar(_), ConstraintKind::Coplanar(_)) if label == "Coplanar" => {
                            true
                        }
                        (held, kind) => held == kind,
                    };
                    (chosen, self.mount(label, relation))
                };
                // Coplanar keeps the datum it has; a new one is on the primary.
                let coplanar = match mate.kind() {
                    ConstraintKind::Coplanar(datum) => ConstraintKind::Coplanar(datum),
                    ConstraintKind::Coincident | ConstraintKind::Concentric => {
                        ConstraintKind::Coplanar(Datum::Primary)
                    }
                };
                let mut without = mates.to_vec();
                without.remove(index);
                ConstraintVm {
                    kind: SelectFieldVm::marked(
                        "Constraint",
                        vec![
                            kind_option("Coplanar", coplanar),
                            kind_option("Concentric", ConstraintKind::Concentric),
                            kind_option("Coincident", ConstraintKind::Coincident),
                        ],
                    ),
                    datum: match mate.kind() {
                        ConstraintKind::Coplanar(_) => Some(SelectFieldVm::marked(
                            "Datum",
                            vec![
                                kind_option("Primary", ConstraintKind::Coplanar(Datum::Primary)),
                                kind_option("Secondary", ConstraintKind::Coplanar(Datum::Secondary)),
                            ],
                        )),
                        ConstraintKind::Coincident | ConstraintKind::Concentric => None,
                    },
                    own: self.own_select("From", &own, |own| {
                        replaced(index, Constraint::of(mate.kind(), own, other.clone()))
                    }),
                    other: self.point_choice("To", &other, RelationSlot::Mate { index }, |other| {
                        replaced(index, Constraint::of(mate.kind(), own.clone(), other))
                    }),
                    remove: self
                        .mount("Remove Constraint", with_mates(without))
                        .with_icon(crate::icon::IconId::Trash2),
                }
            })
            .collect();
        let [x, y, _] = free.origin;
        ConstraintsVm {
            legend: "Constraints",
            constraints,
            add: self.new_mate(mates, free),
            free: Some(axes_field(
                "Offset",
                vec![
                    self.number("Offset X", x, "mm", relation, RelationField::Free(0))
                        .with_key("X")
                        .with_axis(Some(Axis::X)),
                    self.number("Offset Y", y, "mm", relation, RelationField::Free(1))
                        .with_key("Y")
                        .with_axis(Some(Axis::Y)),
                ],
            )),
            angle: Some(axes_field(
                "Angle",
                vec![
                    self.number("Angle Z", free.euler_angles()[2], "°", relation, RelationField::Free(2))
                        .with_key("Z")
                        .with_axis(Some(Axis::Z)),
                ],
            )),
        }
    }

    /// A mate to add, by the other model's point it is with, chosen from the setup's or picked:
    /// resting on it by its Origin until its kind and own point are chosen.
    fn new_mate(&self, mates: &[Constraint], free: &Frame3) -> PointChoiceVm {
        let with = |other: GeometryRef| {
            let mut next = mates.to_vec();
            next.push(Constraint::Coplanar { own: OwnRef::default(), other, datum: Datum::Primary });
            Relation::Constrained { constraints: next, dof_offset: *free }
        };
        let options = self
            .setup
            .relation_points(&self.member.node.occurrence)
            .into_iter()
            .map(|point| (false, self.mount(point.name, with(point.point))))
            .collect();
        let slot = RelationSlot::Mate { index: mates.len() };
        let mode = PickMode::UsePoint {
            setup: self.setup.id.clone(),
            id: self.member.node.occurrence.clone(),
            slot,
        };
        PointChoiceVm {
            select: SelectFieldVm::marked("Add Constraint", options).with_placeholder("Select Point"),
            pick: button(self.state, mode, "Pick in the 3D view", self.locked().as_deref()),
        }
    }

    /// "Position": where it holds its jointed part `node`: at a value, clamping the stock, or in
    /// contact with a point.
    pub(super) fn position(&self, node: &NodeOutline) -> Option<JointPositionVm> {
        let held = node.joint.as_ref()?;
        let (min, max, unit) = match held.motion {
            JointMotion::Rigid => return None,
            JointMotion::Slider { min, max, .. } => (min, max, "mm"),
            JointMotion::Revolute { min, max, .. } => (min, max, "°"),
        };
        let resolved = format!("{} {unit}", measurement(held.value));
        let id = node.node.occurrence.clone();
        let path = node.node.node.clone();
        let set = |label: &str, state: JointState| {
            let edit = OccurrenceEdit::Joint { id: id.clone(), node: path.clone(), state: Some(state) };
            action(self.state, label, occurrence_edit(&self.setup.id, edit))
        };
        let touching = node.touching_point();
        let clamp = touching
            .as_ref()
            .zip(self.stock_face(node))
            .map(|(own, other)| JointState::Contact { own: own.clone(), other });
        let state = held.state.clone();
        let (is_value, is_clamp) = match &state {
            Some(JointState::Contact { other, .. }) => (false, self.setup.is_stock(&other.occurrence)),
            _ => (true, false),
        };
        let mut options = vec![(is_value, set(JOINT_VALUE, JointState::Value { value: held.value }))];
        if let Some(clamp) = clamp {
            options.push((is_clamp, set(JOINT_CLAMP, clamp)));
        }
        let touch_state = match &state {
            Some(touch @ JointState::Contact { .. }) => Some(touch.clone()),
            _ => touching.clone().and_then(|own| {
                let other = self.setup.relation_points(&id).into_iter().next()?.point;
                Some(JointState::Contact { own, other })
            }),
        };
        if let Some(touch) = touch_state.clone() {
            options.push((!is_value && !is_clamp, set(JOINT_CONTACT, touch)));
        }
        let contact = match &state {
            Some(JointState::Contact { own, other }) if !is_clamp => {
                let slot = RelationSlot::Touch { node: path.clone() };
                let mode = PickMode::UsePoint { setup: self.setup.id.clone(), id: id.clone(), slot };
                let points = self.setup.relation_points(&id);
                let mut choices: Vec<(bool, ActionVm)> = points
                    .into_iter()
                    .map(|point| {
                        let state = JointState::Contact { own: own.clone(), other: point.point.clone() };
                        (point.point == *other, set(&point.name, state))
                    })
                    .collect();
                if !choices.iter().any(|(chosen, _)| *chosen) {
                    let state = JointState::Contact { own: own.clone(), other: other.clone() };
                    choices.insert(0, (true, set(&other.to_string(), state)));
                }
                Some(PointChoiceVm {
                    select: SelectFieldVm::marked(JOINT_CONTACT, choices),
                    pick: button(self.state, mode, "Pick in the 3D view", None),
                })
            }
            _ => None,
        };
        let target = JointTarget { setup: self.setup.id.clone(), id: id.clone(), node: path.clone() };
        Some(JointPositionVm {
            mode: SelectFieldVm::marked("Position", options),
            value: is_value.then(|| {
                NumberFieldVm::new("Position", Some(held.value), NumberTarget::Joint(target))
                    .with_unit(Some(unit))
                    .with_range(Some((min, max)))
            }),
            contact,
            resolved,
        })
    }

    /// The stock's face the jointed part `node` would touch: the one facing most against the
    /// direction of the point it touches with.
    fn stock_face(&self, node: &NodeOutline) -> Option<GeometryRef> {
        let own = node.points.iter().find_map(|held| held.point.direction)?;
        let stock = self.setup.stock_node()?;
        stock
            .body_points()
            .into_iter()
            .filter_map(|point| Some((point.direction?, point.point)))
            .min_by(|(a, _), (b, _)| vec3::dot(*a, own).total_cmp(&vec3::dot(*b, own)))
            .map(|(_, point)| point)
    }
}

const JOINT_VALUE: &str = "Value";
const JOINT_CLAMP: &str = "Clamp Stock";
const JOINT_CONTACT: &str = "Contact";
