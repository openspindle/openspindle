//! Tool cards: a tool's name and size, as every tool card shows it.

use openspindle_ports::Tool;

use super::tool_library;
use crate::vm::{ActionVm, ToolCardVm};

/// A tool card that emits `action` when clicked: the tool's name and size, or `empty` without a
/// tool.
pub(super) fn card(tool: Option<&Tool>, empty: &str, slot: Option<String>, action: ActionVm) -> ToolCardVm {
    build(tool, empty, slot, Some(action))
}

/// A card that only shows `tool`.
pub(super) fn shown(tool: &Tool, slot: Option<String>) -> ToolCardVm {
    build(Some(tool), "", slot, None)
}

fn build(tool: Option<&Tool>, empty: &str, slot: Option<String>, action: Option<ActionVm>) -> ToolCardVm {
    let Some(tool) = tool else {
        return ToolCardVm {
            name: empty.to_owned(),
            details: String::new(),
            slot,
            picture: None,
            action,
            badge: None,
            selected: false,
        };
    };
    ToolCardVm {
        name: tool.name.clone(),
        details: details(tool),
        slot,
        picture: tool_library::picture(tool),
        action,
        badge: None,
        selected: false,
    }
}

/// A card for a tool known only by its name and slot, without a library tool.
pub(super) fn named(
    name: String,
    details: String,
    slot: Option<String>,
    action: Option<ActionVm>,
) -> ToolCardVm {
    ToolCardVm { name, details, slot, picture: None, action, badge: None, selected: false }
}

/// "Touch Probe", or "Ø 1.000 mm · 2 Flutes" (without flutes where they are not known).
fn details(tool: &Tool) -> String {
    if tool.kind == openspindle_ports::ToolKind::Probe {
        return "Touch Probe".to_owned();
    }
    let diameter = crate::vm::millimeters(tool.diameter);
    match tool.flutes {
        Some(flutes) => {
            let flutes = crate::format::count(usize::try_from(flutes).unwrap_or_default(), "Flute", "Flutes");
            format!("Ø {diameter} mm · {flutes}")
        }
        None => format!("Ø {diameter} mm"),
    }
}
