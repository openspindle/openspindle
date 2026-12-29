//! The domain's workspace as the ports' `Outline`, in table coordinates (the table's): each setup's
//! setup as its composition places it (`outline_nodes`), its stock and work coordinates, and its
//! operations.

use openspindle_domain::machines::catalog::definition_for_setup;
use openspindle_domain::models::composition::{
    Entity, GeometryRef, Model, NodeRef, OccurrenceSource, Resolved,
};
use openspindle_domain::operations::operation::{Operation, OperationSource};
use openspindle_domain::setup::active::is_suppressed;
use openspindle_domain::setup::setup::{Setup, setup_label};
use openspindle_domain::stock::stock::STOCK_MATERIALS;
use openspindle_domain::stock::surface::{METAL, PLASTIC, StockSurface, stock_surface};
use openspindle_domain::workspace::workspace::WorkspaceState;
use openspindle_ports::{
    self as ports, Finish, Group, MachineCameraOutline, OperationId, OperationKind, OperationOutline,
    Outline, Rgb, SetupId, SetupNoticeOutline, SetupOutline, SetupToolOutline, ToolNumberBinding,
};

use crate::outline_assembly::assembly_outline;

/// A contract timestamp in ms: rounded, at least 0; not finite is 0.
fn millis(ms: f64) -> ports::Millis {
    if ms.is_finite() && ms > 0.0 { ms.round() as ports::Millis } else { 0 }
}

/// A PCB blank's laminate, which shows at its sides and underneath.
const PCB_LAMINATE: Rgb = Rgb::hex(0xcfc68f);

fn finish(color: Rgb, surface: StockSurface) -> Finish {
    Finish::of(color, surface.metallic as f32, surface.roughness as f32)
}

/// The model a setup's stock occurrence is of; None without stock.
fn stock_model(plate: &Setup) -> Option<Model> {
    match &plate.stock()?.model {
        OccurrenceSource::Model { id } => plate.models.0.iter().find(|model| model.id == *id).cloned(),
        _ => None,
    }
}

/// An operation's read side: what it is and its cheap fields. Its parameters, sections, Fusion
/// link and record are filled in by the packages that edit operations.
fn operation_outline(operation: &Operation) -> OperationOutline {
    let (kind, park, file_name) = match &operation.source {
        OperationSource::File(source) => (OperationKind::File, source.park, None),
        OperationSource::Pcb(_) => (OperationKind::Pcb, false, None),
        OperationSource::Probing(_) => (OperationKind::Probing, false, None),
    };
    OperationOutline {
        id: OperationId::new(operation.id.clone()),
        name: operation.name.clone(),
        suppressed: is_suppressed(operation),
        kind,
        stop_before: operation.stop_before,
        revision: operation.revision,
        park,
        file_name,
        fusion: match &operation.source {
            OperationSource::File(source) => {
                source.origin.as_ref().map(|origin| openspindle_ports::FusionLink {
                    document_id: origin.document_id.clone(),
                    document_name: origin.document_name.clone(),
                    program_id: origin.program_id,
                    program_name: origin.program_name.clone(),
                    part: origin.part.as_ref().map(|part| part.name.clone()),
                    feeds: origin.feeds,
                })
            }
            _ => None,
        },
        tools: operation
            .tools
            .iter()
            .map(|binding| ToolNumberBinding { local: binding.local, setup: binding.setup })
            .collect(),
        suppressed_parts: operation.suppressed_parts.clone().unwrap_or_default(),
        task: match &operation.source {
            OperationSource::Probing(source) => Some(source.task()),
            _ => None,
        },
        ..Default::default()
    }
}

/// Whether the material names a PCB blank ("PCB", or `\bpcb\b` or `fr-?4`).
pub(crate) fn is_pcb(material: &str) -> bool {
    let material = material.to_ascii_lowercase();
    let bytes = material.as_bytes();
    let word = |start: usize, length: usize| {
        let edge =
            |byte: Option<&u8>| !byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
        edge(start.checked_sub(1).and_then(|before| bytes.get(before))) && edge(bytes.get(start + length))
    };
    material.match_indices("pcb").any(|(start, _)| word(start, 3))
        || material.contains("fr4")
        || material.contains("fr-4")
}

/// How a block of `material` in `tint` is drawn, its top and the rest: a PCB blank's top is its
/// copper, in its colour, and the rest its laminate; any other block is drawn in its colour with
/// the finish its material names, else matte.
pub(crate) fn block_faces(tint: Rgb, material: &str) -> (Finish, Finish) {
    if is_pcb(material) {
        return (finish(tint, METAL), finish(PCB_LAMINATE, PLASTIC));
    }
    let surface = finish(tint, stock_surface(material));
    (surface, surface)
}

/// The camera of a setup's machine where its composition places it: its lens and the point it
/// looks at, on the table (`table`), with its picture's field of view; None for a machine without
/// one.
fn camera(plate: &Setup, resolved: &Resolved, table: &NodeRef) -> Option<MachineCameraOutline> {
    let camera = definition_for_setup(plate)?.camera.as_ref()?;
    let node = NodeRef::new(&plate.assembly.machine.id, camera.node.clone());
    let at = |point: &str| {
        resolved
            .point_in(&GeometryRef::new(&node, Entity::point(point)), table)
            .ok()
            .map(|spot| spot.position)
    };
    Some(MachineCameraOutline {
        position: at(camera.lens)?,
        target: at(camera.target)?,
        fov: camera.fov,
        aspect: camera.aspect,
    })
}

pub(crate) fn setup_outline(index: usize, plate: &Setup, state: &WorkspaceState) -> SetupOutline {
    let (resolved, table) = (plate.resolved(), plate.table().ok());
    let kit = definition_for_setup(plate);
    SetupOutline {
        id: SetupId::new(plate.id.clone()),
        label: setup_label(plate, index),
        name: plate.name.clone(),
        stock: stock_model(plate),
        wcs: table.as_ref().and_then(|table| resolved.frame_in(&resolved.wcs().ok()?, table).ok()),
        operations: plate
            .operations
            .iter()
            .map(|operation| {
                crate::edit::pcb::with_pcb(
                    crate::edit::operation_params::filled(
                        operation_outline(operation),
                        plate,
                        operation,
                        state,
                    ),
                    plate,
                    operation,
                    state,
                )
            })
            .collect(),
        probing: crate::edit::operation_params::setup_probing(plate, state),
        assembly: assembly_outline(plate, state),
        tools: plate
            .tools
            .iter()
            .map(|entry| SetupToolOutline {
                number: entry.number,
                tool: entry.tool_id.clone(),
                name: entry
                    .tool_id
                    .as_ref()
                    .and_then(|id| state.tools.iter().find(|tool| &tool.id == id))
                    .map(|tool| tool.name.clone()),
                used_by: plate
                    .operations
                    .iter()
                    .filter(|operation| operation.tools.iter().any(|binding| binding.setup == entry.number))
                    .map(|operation| OperationId::new(operation.id.clone()))
                    .collect(),
                probe_slot: kit.is_some_and(|kit| kit.tool_numbers.is_probe(entry.number)),
            })
            .collect(),
        groups: plate
            .groups
            .iter()
            .map(|group| Group {
                id: group.id.clone(),
                name: group.name.clone(),
                section_ids: group.section_ids.clone(),
            })
            .collect(),
        notices: plate
            .notices
            .iter()
            .map(|notice| SetupNoticeOutline {
                id: notice.id.clone(),
                message: notice.message.clone(),
                created_at: millis(notice.created_at),
            })
            .collect(),
        example: plate.example,
        camera: table.as_ref().and_then(|table| camera(plate, &resolved, table)),
        definition: kit.map(|kit| kit.id.to_owned()),
        table: kit.map(|kit| kit.table()),
        bed: kit.map(|kit| kit.bed()),
    }
}

/// The workspace's outline: its setups, libraries, rules, height maps, the machines' machine definitions and
/// the project's device; every field written out.
pub(crate) fn outline(state: &WorkspaceState) -> Outline {
    Outline {
        name: state.project.name.clone(),
        selected: state.selected_setup_id.clone().map(SetupId::new),
        setups: state
            .setups
            .iter()
            .enumerate()
            .map(|(index, plate)| setup_outline(index, plate, state))
            .collect(),
        tools: state.tools.to_vec(),
        default_tool: state.default_tool_id.clone(),
        rule_settings: crate::edit::rules::settings_outline(&state.rule_settings),
        rules: crate::edit::rules::rule_outlines(),
        probe_anchor: Some(crate::probe_anchor::outline(state)),
        stock_materials: STOCK_MATERIALS.iter().map(|material| (*material).to_owned()).collect(),
        height_maps: state
            .height_maps
            .iter()
            .map(|(id, map)| ports::StoredHeightMap { device_id: id.to_owned(), map: map.clone() })
            .collect(),
        definitions: crate::definition::definitions(),
        new_setup: crate::new_setup::new_setup(state),
        project_device: state.project.profile.device_id.clone(),
        saved_positions: crate::edit::saved_positions::outlines(state),
    }
}
