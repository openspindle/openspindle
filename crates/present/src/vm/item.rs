//! The shapes lists, tiles and headers are made of, one each: the media before a title, a row of
//! a list, a tile to choose, and a header (a dialog's, a card's, a section's). Every screen that
//! lists, tiles or heads something builds these; none has a row, tile or header of its own.

use openspindle_ports::{Finish, Rgb};

use super::{
    ActionVm, Availability, BadgeVm, ChoiceActionVm, IssueVm, MenuEntryVm, ModelPictureVm, StatusVm,
    StrategyPictureVm, ToggleVm, ToolPictureVm,
};
use crate::icon::IconId;
use crate::image::ImageVm;

/// What stands before a title (a row's, a tile's, a header's, a select option's) on its muted
/// ground: one painter draws every kind (`widgets::paint_media`).
#[derive(Clone, Debug, PartialEq)]
pub enum MediaVm {
    Icon(IconId),
    /// A picture, its icon until it is fetched.
    Image(ImageVm),
    /// A colour's swatch: a stock's.
    Colour(Rgb),
    /// A material's swatch, shaded as it is finished.
    Material(Finish),
    /// A tool drawn whole from its dimensions; a wrench without them.
    Tool(Option<ToolPictureVm>),
    /// A model's picture, in the theme's look.
    Model(ModelPictureVm),
    /// A probing strategy's scene, once it is made; its picture until then.
    Scene {
        picture: ImageVm,
        scene: Option<StrategyPictureVm>,
    },
}

/// A state's icon at a row's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowMarkVm {
    pub icon: IconId,
    pub tooltip: &'static str,
}

/// A row of a list (`widgets::item_row`): its check, media, title and description, its badges,
/// whether it is selected, what a click on it does, its row actions (shown at its end while it is
/// hovered, and in its menu too), its right-click menu, and the issues listed under it.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRowVm {
    /// Salts the row's id: stable while the row is the same thing.
    pub id: String,
    pub media: Option<MediaVm>,
    pub title: String,
    /// The line under the title: "Wood · 100.000 × 80.000 × 8.000 mm".
    pub description: Option<String>,
    /// After the title, in order.
    pub badges: Vec<BadgeVm>,
    pub selected: bool,
    /// What a click on the row emits; None for a row that only shows.
    pub open: Option<ActionVm>,
    /// A row the caller chooses (a dialog's choice that no command records): a click is read from
    /// the row's response, allowed or refused with its reason as this says.
    pub choose: Option<Availability>,
    /// At its end while it is hovered, each also in its menu.
    pub actions: Vec<ActionVm>,
    pub menu: Vec<MenuEntryVm>,
    /// A checkbox before it: a row that is in or out of a set (a document to import).
    pub check: Option<ToggleVm>,
    /// A state's icon before the title, named by its tooltip: a check's Passed or Failed.
    pub mark: Option<RowMarkVm>,
    /// Under it, one to a line: what a check found.
    pub issues: Vec<IssueVm>,
}

impl ItemRowVm {
    /// A row `id` titled `title`, with nothing more.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            media: None,
            title: title.into(),
            description: None,
            badges: Vec::new(),
            selected: false,
            open: None,
            choose: None,
            actions: Vec::new(),
            menu: Vec::new(),
            check: None,
            mark: None,
            issues: Vec::new(),
        }
    }

    /// The same row, led by `media`.
    pub fn with_media(mut self, media: MediaVm) -> Self {
        self.media = Some(media);
        self
    }

    /// The same row, `description` under its title.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The same row, selected while `selected`.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The same row, emitting `open` when clicked.
    pub fn with_open(mut self, open: ActionVm) -> Self {
        self.open = Some(open);
        self
    }

    /// The same row, chosen by the caller while `availability` allows.
    pub fn with_choice(mut self, availability: Availability) -> Self {
        self.choose = Some(availability);
        self
    }

    /// The same row, `action` at its end while hovered and in its menu.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.menu.push(MenuEntryVm::action(action.clone()));
        self.actions.push(action);
        self
    }

    /// The same row, `entries` in its menu after what it has.
    pub fn with_menu(mut self, entries: impl IntoIterator<Item = MenuEntryVm>) -> Self {
        self.menu.extend(entries);
        self
    }

    /// The same row, led by the state `icon`, which `tooltip` names.
    pub fn with_mark(mut self, icon: IconId, tooltip: &'static str) -> Self {
        self.mark = Some(RowMarkVm { icon, tooltip });
        self
    }

    /// The same row, `issues` under it.
    pub fn with_issues(mut self, issues: Vec<IssueVm>) -> Self {
        self.issues = issues;
        self
    }
}

/// A tile to choose (`widgets::choice_tile`), one of a set laid out by `widgets::tile_grid`: its
/// media, its title (the choice's label), explained by its tooltip, and a note, the choice it
/// makes and whether it is the one chosen, and the buttons at its foot. Choosing it is refused, with its
/// reason, as the choice's action is.
#[derive(Clone, Debug, PartialEq)]
pub struct TileVm {
    /// Salts the tile's id: stable while the tile is the same choice.
    pub id: String,
    pub media: MediaVm,
    /// Its tooltip: one sentence on what the choice does.
    pub hint: Option<String>,
    /// A muted line under its title: what holds for this choice.
    pub note: Option<String>,
    pub choice: ChoiceActionVm,
    /// At its foot, in order (Start Interactive, Add to Setup).
    pub actions: Vec<ActionVm>,
}

impl TileVm {
    /// A tile `id` showing `media`, making `choice`.
    pub fn new(id: impl Into<String>, media: MediaVm, choice: ChoiceActionVm) -> Self {
        Self { id: id.into(), media, hint: None, note: None, choice, actions: Vec::new() }
    }

    /// Its title: what choosing it says.
    pub fn title(&self) -> &str {
        self.choice.action.label()
    }

    /// The same tile, explained by `hint` in its tooltip.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same tile, `note` under its title.
    pub fn with_note(mut self, note: Option<String>) -> Self {
        self.note = note;
        self
    }

    /// The same tile, `action` at its foot after the ones it has.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.actions.push(action);
        self
    }
}

/// A header: a dialog's (`dialogs::header_vm`), a card's (`widgets::card_header`) or a section's
/// (`widgets::section_header`, the same row without the card). Its media, title (explained by its
/// hint) and status in one row with its icon buttons and close at the end, then its description.
/// A dialog's close is the dialog's own (`DialogVm::dismiss`), drawn by the host.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderVm {
    /// Before the title: a card's icon, a dialog's media.
    pub media: Option<MediaVm>,
    pub title: String,
    pub hint: Option<String>,
    /// After the title: a count, a state ("Connected"), or work under way.
    pub status: Option<StatusVm>,
    /// The line under the title.
    pub description: Option<String>,
    /// At its end, in order, as small labelled buttons.
    pub actions: Vec<ActionVm>,
    /// After them, in order, as icon buttons named by their tooltips.
    pub icon_actions: Vec<ActionVm>,
    /// The ✕ after the actions: a floating card's.
    pub close: Option<ActionVm>,
    /// Drawn in the muted foreground: what has not happened yet.
    pub muted: bool,
    /// A menu after the actions: Add, from what it can be a copy of.
    pub menu: Option<HeaderMenuVm>,
    /// A switch with its label before the status, at the row's end.
    pub toggle: Option<ToggleVm>,
}

/// A header's menu: the icon that opens it, its name, and its entries.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderMenuVm {
    pub icon: IconId,
    pub title: String,
    pub entries: Vec<MenuEntryVm>,
}

impl HeaderVm {
    /// A header titled `title`, with nothing more.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            media: None,
            title: title.into(),
            hint: None,
            status: None,
            description: None,
            actions: Vec::new(),
            icon_actions: Vec::new(),
            close: None,
            muted: false,
            menu: None,
            toggle: None,
        }
    }

    /// The same header, `toggle` (its label and switch) at the row's end.
    pub fn with_toggle(mut self, toggle: ToggleVm) -> Self {
        self.toggle = Some(toggle);
        self
    }

    /// The same header, `menu` after its actions.
    pub fn with_menu(mut self, menu: HeaderMenuVm) -> Self {
        self.menu = Some(menu);
        self
    }

    /// The same header, led by `media`.
    pub fn with_media(mut self, media: MediaVm) -> Self {
        self.media = Some(media);
        self
    }

    /// The same header, its title explained by `hint`.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The same header, `status` after its title.
    pub fn with_status(mut self, status: StatusVm) -> Self {
        self.status = Some(status);
        self
    }

    /// The same header, `description` under its title.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The same header, `action` at its end after the ones it has.
    pub fn with_action(mut self, action: ActionVm) -> Self {
        self.actions.push(action);
        self
    }

    /// The same header, `action` at its end as an icon button after the ones it has.
    pub fn with_icon_action(mut self, action: ActionVm) -> Self {
        self.icon_actions.push(action);
        self
    }

    /// The same header, closed by `close`.
    pub fn with_close(mut self, close: ActionVm) -> Self {
        self.close = Some(close);
        self
    }
}
