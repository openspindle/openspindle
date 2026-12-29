//! The machines' machine definitions as the outline reads them (`Outline::definitions`): their product image, the
//! device models they are for, default port, anchors and G-code glossary. Fixture catalogues and
//! probing strategies are left to the packages that show them.

use std::sync::{Arc, LazyLock};

use openspindle_domain::compile::nc_unit::combine_refusal;
use openspindle_domain::machines::catalog::MACHINE_DEFINITIONS;
use openspindle_domain::machines::definition::MachineDefinition;
use openspindle_machine::firmware::default_firmware;
use openspindle_nc::glossary::{NC_GLOSSARY_GROUPS, NcGlossaryEntry, NcSupport};
use openspindle_ports::{
    AnchorNotes, DefinitionAnchor, DefinitionJogOutline, GlossaryEntryOutline, GlossarySupport,
    KeptNumberOutline, MachineDefinitionOutline, PictureSize, ToolNumbersOutline,
};

/// Every machine definition, in the catalog's order, made once: the glossary's combine checks read NC.
static DEFINITIONS: LazyLock<Vec<MachineDefinitionOutline>> =
    LazyLock::new(|| MACHINE_DEFINITIONS.iter().copied().map(definition).collect());

/// The machine definitions the outline lists, in the catalog's order.
pub(crate) fn definitions() -> Vec<MachineDefinitionOutline> {
    DEFINITIONS.clone()
}

fn definition(kit: &'static MachineDefinition) -> MachineDefinitionOutline {
    let image = kit.image_url.trim_start_matches('/');
    MachineDefinitionOutline {
        id: kit.id.to_owned(),
        model: kit.device_models.first().map_or_else(String::new, |model| (*model).to_owned()),
        device_models: kit.device_models.iter().map(|model| (*model).to_owned()).collect(),
        name: kit.name.to_owned(),
        machine_model: kit.machine.id.clone(),
        image: (!image.is_empty()).then(|| image.to_owned()),
        // One controller family so far: its port is every machine definition's.
        default_port: Some(default_firmware().default_port()),
        anchors: kit
            .anchors
            .iter()
            .filter_map(|id| kit.machine.root.at(&kit.table)?.point(id))
            .map(|anchor| DefinitionAnchor { id: anchor.id.clone(), name: anchor.name.clone() })
            .collect(),
        tool_numbers: tool_numbers(kit),
        glossary: glossary(kit),
        anchor_notes: anchor_notes(kit),
        simulator: kit.simulator.map(|simulator| simulator.name.to_owned()),
        jog: DefinitionJogOutline {
            steps: kit.jog.steps.to_vec(),
            step: kit.jog.step,
            speeds: kit.jog.speeds.to_vec(),
            speed: kit.jog.speed,
        },
        work_offset_tolerance: kit.work_offset_tolerance,
        camera_pictures: kit
            .camera
            .iter()
            .flat_map(|camera| camera.pictures)
            .map(|&(width, height)| PictureSize { width, height })
            .collect(),
    }
}

/// The tool numbers the machine definition's machine selects its tools by, with the domain's refusals.
fn tool_numbers(kit: &MachineDefinition) -> ToolNumbersOutline {
    let numbers = &kit.tool_numbers;
    let (first, last) = (*numbers.tools.start(), *numbers.tools.end());
    ToolNumbersOutline {
        first,
        last,
        out_of_range: numbers.refusal(last.saturating_add(1)).unwrap_or_default(),
        kept: numbers
            .kept
            .iter()
            .map(|kept| KeptNumberOutline {
                number: kept.number,
                name: kept.name.to_owned(),
                probe: kept.probe,
                refusal: numbers.refusal(kept.number).unwrap_or_default(),
            })
            .collect(),
    }
}

/// What a machine definition's firmware does when its anchors move, for one that keeps its other anchors as
/// offsets from the first and places its tool setter and tool changer from it
/// (`MachineDefinition::anchors_follow_first`).
fn anchor_notes(kit: &MachineDefinition) -> Option<AnchorNotes> {
    kit.anchors_follow_first.then(|| AnchorNotes {
        first_moved: "The machine also places its tool setter and tool rack from {first}, once it is reset.".into(),
        follow_hint: "The machine keeps its other anchors as offsets from the first, and the anchors you added keep theirs from it too, so they move with it unless they stay where they are.".into(),
    })
}

/// The machine definition's glossary in the order of its groups, each group's entries as the machine definition lists them.
fn glossary(kit: &'static MachineDefinition) -> Arc<[GlossaryEntryOutline]> {
    NC_GLOSSARY_GROUPS
        .iter()
        .flat_map(|(group, heading)| {
            kit.glossary.iter().filter(move |entry| entry.group == *group).map(move |entry| (entry, *heading))
        })
        .map(|(entry, heading)| glossary_entry(kit, entry, heading))
        .collect()
}

fn glossary_entry(
    kit: &'static MachineDefinition,
    entry: &NcGlossaryEntry,
    heading: &str,
) -> GlossaryEntryOutline {
    GlossaryEntryOutline {
        code: entry.code.to_owned(),
        name: entry.name.to_owned(),
        description: entry.description.to_owned(),
        words: entry.words.to_owned(),
        example: entry.example.to_owned(),
        group: heading.to_owned(),
        machine: match entry.machine {
            NcSupport::Runs => GlossarySupport::Runs,
            NcSupport::Ignored => GlossarySupport::Ignored,
            NcSupport::Unsupported => GlossarySupport::Unsupported,
        },
        refusal: combine_refusal(&entry.example, |words, state| kit.read_nc_block(words, state)),
    }
}
