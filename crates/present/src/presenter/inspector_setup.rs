//! The inspector (P17): the panel of what the tree selects: the setup's, a node's of its
//! composition (the machine, a fixture, the stock, the part, a model they are made of), a
//! point's, an operation's (P18, F6) or a coordinate's, and nothing for what has none; and the
//! project review dialog.

use openspindle_app::{AppState, Command, PickMode};
use openspindle_ports::composition::{
    Entity, GeometryRef, NodeOutline, NodeRef, OccurrenceEdit, OccurrenceFlags,
};
use openspindle_ports::{
    AssistMode, CoordinateItem, Edit, ItemRef, SetupAssists, SetupId, SetupOutline, SetupPatch,
};

use super::coordinates::find;
use super::design_inspector::Editor;
use super::model_panel::{ModelNode, UseNode, library_model};
use super::point_panel::{ModelPoint, PointSubject};
use super::prepare_tree::occurrence_edit;
use super::relation::Relating;
use super::{action, inspector_operation};
use crate::icon::IconId;
use crate::vm::{
    ActionVm, EmptyVm, FieldGroupVm, FieldKindVm, FieldVm, InspectorVm, PointPanelVm, SelectFieldVm,
    SetupInspectorVm, TextFieldVm, ToggleVm, XyzVm, setup,
};

pub(super) fn vm(state: &AppState) -> InspectorVm {
    let outline = &state.workspace.outline;
    let Some(plate) = outline.selected_setup() else {
        return match outline.setups.is_empty() {
            true => InspectorVm::Empty(EmptyVm::new("No setup").with_icon(IconId::Layers3)),
            false => InspectorVm::Empty(EmptyVm::new("No setup selected").with_icon(IconId::Layers3)),
        };
    };
    if let Some(operation) = inspector_operation::vm(state) {
        return InspectorVm::Operation(Box::new(operation));
    }
    let Some(item) = state.prepare.selection.iter().rev().find(|item| item.setup() == &plate.id) else {
        return InspectorVm::Setup(SetupInspectorVm {
            id: plate.id.clone(),
            title: plate.label.clone(),
            groups: setup_groups(state, plate),
        });
    };
    match item {
        ItemRef::Node { node, .. } => model_inspector(state, plate, node),
        ItemRef::Point { point, .. } => point_inspector(state, plate, point)
            .map_or(InspectorVm::Nothing, |point| InspectorVm::Point(Box::new(point))),
        // The work origin's panel wherever it is selected: its model panel, with its joint.
        ItemRef::Coordinate { coordinate: CoordinateItem::WorkOrigin, .. } => match &plate.assembly.wcs {
            Some(wcs) => model_inspector(state, plate, &NodeRef::root(wcs)),
            None => InspectorVm::Nothing,
        },
        ItemRef::Coordinate { coordinate, .. } => super::inspector_coordinate::vm(state, plate, coordinate)
            .map_or(InspectorVm::Nothing, |coordinate| InspectorVm::Point(Box::new(coordinate))),
        _ => InspectorVm::Nothing,
    }
}

fn edit(state: &AppState, label: impl Into<String>, edit: Edit) -> ActionVm {
    action(state, label, Command::Edit(edit))
}

// ---------------------------------------------------------------------------------------------
// Setup

fn setup_groups(state: &AppState, plate: &SetupOutline) -> Vec<FieldGroupVm> {
    let text = FieldKindVm::Text(TextFieldVm::setup_name(plate.id.clone(), plate.name.clone()));
    let machine = FieldKindVm::Select(super::profiles::machine_field(state));
    vec![FieldGroupVm::new(vec![FieldVm::new(text), FieldVm::new(machine)]), accessories(state, plate)]
}

/// The setup's Accessories: what its program does with each, here and on the Job page before Run.
pub(super) fn accessories(state: &AppState, plate: &SetupOutline) -> FieldGroupVm {
    let assists = assists(state, plate).into_iter().map(|select| FieldVm::new(FieldKindVm::Select(select)));
    FieldGroupVm::titled("Accessories", assists.collect())
}

// ---------------------------------------------------------------------------------------------
// Nodes

/// The model panel of the node `node` of `setup`'s composition, as the setup's outline places
/// it: the occurrence's side, and the model's: the stock's, a model of the project's, or the Models
/// library's it is an occurrence of.
fn model_inspector(state: &AppState, plate: &SetupOutline, node: &NodeRef) -> InspectorVm {
    let Some(root) = plate.assembly.root.as_ref() else { return InspectorVm::Nothing };
    let (Some(outline), Some(member)) = (find(root, node), find(root, &NodeRef::root(&node.occurrence)))
    else {
        return InspectorVm::Nothing;
    };
    let own_root = node.node.is_root();
    let stock = plate.is_stock(&node.occurrence);
    let editor = match (stock, plate.stock.as_ref()) {
        (true, Some(model)) => Some(Editor::project(state, model)),
        _ => library_model(state, member).map(|info| Editor::of(state, info)),
    };
    let model = editor.map(|editor| ModelNode { editor, path: node.node.clone() });
    let stock = stock && own_root;
    let placed = !plate.is_machine(&member.node.occurrence) && !plate.is_wcs(&member.node.occurrence);
    let flags = match own_root && placed {
        true => flags(state, plate, member),
        false => Vec::new(),
    };
    let member = UseNode { relating: Relating { state, setup: plate, member }, node: outline, stock, flags };
    super::model_panel::panel(model.as_ref(), Some(member))
        .map_or(InspectorVm::Nothing, |panel| InspectorVm::Model(Box::new(panel)))
}

/// An occurrence's flags: Locked, On the machine and May be cut; the work origin, which draws nothing, is
/// only locked.
fn flags(state: &AppState, plate: &SetupOutline, member: &NodeOutline) -> Vec<ToggleVm> {
    let flag = |label: &str, hint: &str, on: bool, flags: OccurrenceFlags| {
        let edit = OccurrenceEdit::Flags { id: member.node.occurrence.clone(), flags };
        let action = action(state, label, occurrence_edit(&plate.id, edit));
        ToggleVm { label: label.to_owned(), on: Some(on), action, hint: Some(hint.to_owned()) }
    };
    vec![
        flag(
            "Suppressed",
            "Not drawn, and nothing collides with it.",
            member.suppressed,
            OccurrenceFlags { suppressed: Some(!member.suppressed), ..OccurrenceFlags::default() },
        ),
        flag(
            "Sacrificial",
            "The tool may cut into it.",
            member.machinable,
            OccurrenceFlags { machinable: Some(!member.machinable), ..OccurrenceFlags::default() },
        ),
    ]
}

/// The panel of the point `point` of `setup`'s composition: the model's point where the Models
/// library has the model, and where it is relative to the setup's WCS; None where the setup has
/// no such point.
fn point_inspector(state: &AppState, plate: &SetupOutline, point: &GeometryRef) -> Option<PointPanelVm> {
    let root = plate.assembly.root.as_ref()?;
    let node = find(root, &point.node_ref())?;
    let (title, at, id) = match &point.entity {
        Entity::Origin => ("Origin".to_owned(), node.origin, None),
        Entity::Point(id) => {
            let held = node.points.iter().find(|held| held.point.id == *id)?;
            (held.point.name.clone(), Some(held.point.position), Some(id.clone()))
        }
        Entity::Face(_) | Entity::Edge(_) | Entity::Vertex(_) => return None,
    };
    let member = find(root, &NodeRef::root(&point.occurrence))?;
    let model = id.zip(library_model(state, member)).map(|(id, info)| ModelPoint {
        editor: Editor::of(state, info),
        holder: point.node.clone(),
        id,
        pick: Some(super::picking::button(
            state,
            PickMode::ModelPoint { setup: plate.id.clone(), point: point.clone() },
            "Pick",
            None,
        )),
    });
    let wcs = at.zip(plate.wcs).map(|(at, wcs)| wcs.local(at));
    let readings =
        wcs.map(|at| super::inspector_coordinate::shown("WCS", XyzVm::of(at))).into_iter().collect();
    Some(super::point_panel::panel(PointSubject {
        key: format!("{}:{point}", plate.id),
        title,
        name: None,
        model,
        readings,
    }))
}

// ---------------------------------------------------------------------------------------------
// Assists

fn assists(state: &AppState, plate: &SetupOutline) -> [SelectFieldVm; 4] {
    let id = &plate.id;
    let assists = plate.assembly.assists;
    [
        assist(state, id, assists, "Vacuum", |a| &mut a.vacuum),
        assist(state, id, assists, "Air Blow", |a| &mut a.blow),
        assist(state, id, assists, "Bed Cleaning", |a| &mut a.bed_clean),
        assist(state, id, assists, "Anti-Static", |a| &mut a.anti_static),
    ]
}

fn mode_label(mode: AssistMode) -> &'static str {
    match mode {
        AssistMode::Device => "Machine Default",
        AssistMode::On => "On",
        AssistMode::Off => "Off",
    }
}

/// One accessory's select: Device Default, On, Off, each the setup's assists with it changed.
fn assist(
    state: &AppState,
    plate: &SetupId,
    assists: SetupAssists,
    label: &'static str,
    field: fn(&mut SetupAssists) -> &mut AssistMode,
) -> SelectFieldVm {
    let mut current = assists;
    let mode = *field(&mut current);
    let option = |choice: AssistMode| {
        let mut next = assists;
        *field(&mut next) = choice;
        let patch = SetupPatch { assists: Some(next) };
        edit(state, mode_label(choice), setup(plate, patch))
    };
    let modes = [AssistMode::Device, AssistMode::On, AssistMode::Off];
    SelectFieldVm::new(
        label,
        modes.into_iter().map(option).collect(),
        modes.iter().position(|choice| *choice == mode),
    )
}
