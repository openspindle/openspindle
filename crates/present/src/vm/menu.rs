//! A menu's entries: the one shape every menu is made of, whatever opens it (a row's right-click,
//! a toolbar's dropdown, the 3D view's style menu, the menu bar). `widgets::menu_entries` draws
//! them in any menu; an entry says only its verb, as its row's menu does (design language §1).

use super::{ActionVm, ChoiceActionVm, ToggleVm};
use crate::icon::IconId;
use crate::vm::Availability;

/// An entry of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntryVm {
    /// A command, with its shortcut as the platform shows it ("⌘D", "Ctrl+D").
    Action {
        action: ActionVm,
        shortcut: Option<String>,
    },
    /// A setting that is on or off, checked while on.
    Toggle {
        toggle: ToggleVm,
        shortcut: Option<String>,
    },
    /// One of a set of which one is chosen, marked while it is (a visual style, a camera), with
    /// its shortcut as the platform shows it.
    Choice {
        choice: ChoiceActionVm,
        shortcut: Option<String>,
    },
    /// A submenu: its label and icon, whether it can be opened, and its entries.
    Submenu {
        label: String,
        icon: Option<IconId>,
        availability: Availability,
        entries: Vec<MenuEntryVm>,
    },
    /// A heading over the entries after it, up to the next separator.
    Label(String),
    Separator,
    /// Opens the row's name for editing in place, labelled "Rename"; the row it belongs to does
    /// the rest.
    Rename(String),
}

impl MenuEntryVm {
    /// `action`, without a shortcut.
    pub fn action(action: ActionVm) -> Self {
        Self::Action { action, shortcut: None }
    }

    /// `toggle`, without a shortcut.
    pub fn toggle(toggle: ToggleVm) -> Self {
        Self::Toggle { toggle, shortcut: None }
    }

    /// A submenu `label` holding `entries`: it can be opened while any of its entries can be used,
    /// and is refused for the first one's reason otherwise.
    pub fn submenu(label: impl Into<String>, icon: Option<IconId>, entries: Vec<MenuEntryVm>) -> Self {
        let availability = match entries.iter().any(MenuEntryVm::enabled) {
            true => Availability::allowed(),
            false => {
                let reason = entries.iter().find_map(MenuEntryVm::reason).unwrap_or(super::UNAVAILABLE);
                Availability::unavailable(reason)
            }
        };
        Self::Submenu { label: label.into(), icon, availability, entries }
    }

    /// The same entry, `shortcut` shown at its end (an action, a toggle or a choice; others have
    /// none).
    pub fn with_shortcut(self, shortcut: Option<String>) -> Self {
        match self {
            Self::Action { action, .. } => Self::Action { action, shortcut },
            Self::Toggle { toggle, .. } => Self::Toggle { toggle, shortcut },
            Self::Choice { choice, .. } => Self::Choice { choice, shortcut },
            other => other,
        }
    }

    /// Whether it can be used now: a command, a setting or a choice that is enabled, or a submenu
    /// that can be opened. Labels and separators cannot be used; renaming always can.
    pub fn enabled(&self) -> bool {
        match self {
            Self::Action { action, .. } => action.enabled(),
            Self::Toggle { toggle, .. } => toggle.action.enabled(),
            Self::Choice { choice, .. } => choice.action.enabled(),
            Self::Submenu { availability, .. } => availability.allowed,
            Self::Label(_) | Self::Separator => false,
            Self::Rename(_) => true,
        }
    }

    /// Why it cannot be used, for an entry that can be and is refused.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Action { action, .. } => action.reason(),
            Self::Toggle { toggle, .. } => toggle.action.reason(),
            Self::Choice { choice, .. } => choice.action.reason(),
            Self::Submenu { availability, .. } => super::reason_of(availability),
            Self::Label(_) | Self::Separator | Self::Rename(_) => None,
        }
    }
}
