//! The native menu bar (macOS, muda): the catalog's menus (File, Edit, View, Machine, Help), with
//! the catalog's labels and shortcuts, each item enabled as `availability` says. The bar sits outside
//! the window, so Machine › Stop (⌘.) still works while a file dialog's sheet takes the window's
//! input. Run is in no menu: the catalog lists it in none.
//!
//! The app menu holds Settings and Quit, where macOS puts them, and the system's items; a Window
//! menu has the system's. There is no Cut, Copy or Paste: egui reads those keys itself, and an
//! item with them would take them from its text fields.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use muda::accelerator::{Key, KeyAccelerator, Modifiers, NamedKey};
use muda::{AboutMetadata, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use openspindle_app::{Command, CommandSpec, Core, MachineCmd, Shortcut, catalog, spec};

/// The app menu's title (macOS shows the bundle's name in its place).
const APP: &str = "OpenSpindle";
/// The catalog's menu macOS treats as Help (its search field): last in the bar, after Window.
const HELP: &str = "Help";
/// The catalog's File items that go in the app menu instead.
const SETTINGS: &str = "shell.settings";
const QUIT: &str = "shell.close";

/// The bar, its items and the clicks on them.
pub struct NativeMenus {
    /// The bar the app shows; kept so its items stay alive.
    _bar: Menu,
    items: Vec<Item>,
    clicks: Receiver<MenuId>,
    /// Whether the shortcuts are off, as they are while a text field has the keyboard.
    shortcuts_off: bool,
}

/// A menu item and the command it dispatches.
struct Item {
    native: MenuItem,
    command: Command,
    shortcut: Option<KeyAccelerator>,
    enabled: bool,
}

impl Item {
    /// Stop keeps its shortcut while the user types, as in the window; so do Settings and Quit,
    /// whose keys a text field does not use.
    fn keeps_shortcut_while_typing(&self) -> bool {
        self.command == Command::Machine(MachineCmd::Stop)
            || [SETTINGS, QUIT].iter().any(|id| *self.native.id() == *id)
    }
}

impl NativeMenus {
    /// Builds the bar from the catalog and makes it the app's. `wake` starts a frame, so a click
    /// is dispatched at once, also while a sheet holds the window. `None` when muda refused an
    /// item; the window's own menus stay then.
    pub fn install(wake: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        match build() {
            Ok((bar, items, help)) => {
                let (send, clicks) = mpsc::channel();
                muda::MenuEvent::set_event_handler(Some(move |event: muda::MenuEvent| {
                    let _ = send.send(event.id);
                    wake();
                }));
                bar.init_for_nsapp();
                // After init_for_nsapp, as muda asks.
                if let Some(help) = &help {
                    help.set_as_help_menu_for_nsapp();
                }
                log::info!("Native menus on ({} items)", items.len());
                Some(Self { _bar: bar, items, clicks, shortcuts_off: false })
            }
            Err(error) => {
                log::error!("The native menus could not be built ({error}); the window's menus stay");
                None
            }
        }
    }

    /// The commands of the items clicked since the last call, in order.
    pub fn take(&self) -> Vec<Command> {
        self.clicks
            .try_iter()
            .filter_map(|id| self.items.iter().find(|item| *item.native.id() == id))
            .map(|item| item.command.clone())
            .collect()
    }

    /// Enables each item as `core` allows its command. While `typing` (a text field has the
    /// keyboard) only Stop, Settings and Quit keep their shortcuts, so the others' keys reach
    /// the field.
    pub fn update(&mut self, core: &Core, typing: bool) {
        for item in &mut self.items {
            let enabled = core.availability(&item.command).allowed;
            if enabled != item.enabled {
                item.native.set_enabled(enabled);
                item.enabled = enabled;
            }
        }
        if typing == self.shortcuts_off {
            return;
        }
        self.shortcuts_off = typing;
        for item in
            self.items.iter().filter(|item| item.shortcut.is_some() && !item.keeps_shortcut_while_typing())
        {
            let shortcut = if typing { None } else { item.shortcut.clone() };
            if let Err(error) = item.native.set_key_accelerator(shortcut) {
                log::warn!("The shortcut of {} could not change: {error}", item.native.text());
            }
        }
    }
}

/// The bar: the app menu, the catalog's menus in its order, then Window, then Help (returned too,
/// to be made the app's Help menu).
fn build() -> muda::Result<(Menu, Vec<Item>, Option<Submenu>)> {
    let bar = Menu::new();
    let mut items = Vec::new();
    // An item for a catalog entry that takes no arguments; `shortcut` is the menu's key for it.
    let mut item = |spec: &CommandSpec, label: &str, shortcut: Option<KeyAccelerator>| {
        let command = spec.command()?;
        let native = MenuItem::with_id(spec.id, label, false, None);
        if let Err(error) = native.set_key_accelerator(shortcut.clone()) {
            log::warn!("{label} gets no shortcut: {error}");
        }
        items.push(Item { native: native.clone(), command, shortcut, enabled: false });
        Some(native)
    };

    let app = Submenu::new(APP, true);
    let about = AboutMetadata {
        name: Some(APP.into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        ..Default::default()
    };
    app.append(&PredefinedMenuItem::about(None, Some(about)))?;
    app.append(&PredefinedMenuItem::separator())?;
    if let Some(settings) = spec(SETTINGS).and_then(|s| item(s, s.label, s.shortcut.map(accelerator))) {
        app.append(&settings)?;
        app.append(&PredefinedMenuItem::separator())?;
    }
    app.append(&PredefinedMenuItem::services(None))?;
    app.append(&PredefinedMenuItem::separator())?;
    app.append(&PredefinedMenuItem::hide(None))?;
    app.append(&PredefinedMenuItem::hide_others(None))?;
    app.append(&PredefinedMenuItem::show_all(None))?;
    app.append(&PredefinedMenuItem::separator())?;
    // ⌘Q is macOS's own Quit key, not the catalog's. Quit asks about unsaved changes and a
    // running job first.
    let quit_key = KeyAccelerator::new(Modifiers::META, Key::Character("q".into()));
    if let Some(quit) = spec(QUIT).and_then(|s| item(s, &format!("Quit {APP}"), Some(quit_key))) {
        app.append(&quit)?;
    }
    bar.append(&app)?;

    let mut menus: Vec<(&str, Submenu)> = Vec::new();
    for spec in catalog().iter().filter(|spec| ![SETTINGS, QUIT].contains(&spec.id)) {
        let Some(title) = spec.menu else { continue };
        let Some(native) = item(spec, spec.label, spec.shortcut.map(accelerator)) else { continue };
        let index = match menus.iter().position(|(t, _)| *t == title) {
            Some(index) => index,
            None => {
                menus.push((title, Submenu::new(title, true)));
                menus.len() - 1
            }
        };
        menus[index].1.append(&native)?;
    }
    let help = menus.iter().position(|(title, _)| *title == HELP).map(|index| menus.remove(index).1);
    for (_, menu) in &menus {
        bar.append(menu)?;
    }

    let window = Submenu::new("Window", true);
    window.append(&PredefinedMenuItem::minimize(None))?;
    window.append(&PredefinedMenuItem::maximize(None))?;
    window.append(&PredefinedMenuItem::fullscreen(None))?;
    window.append(&PredefinedMenuItem::separator())?;
    window.append(&PredefinedMenuItem::bring_all_to_front(None))?;
    bar.append(&window)?;
    window.set_as_windows_menu_for_nsapp();
    if let Some(help) = &help {
        bar.append(help)?;
    }

    Ok((bar, items, help))
}

/// A catalog shortcut as a menu key: ⌘ is Command, the key's character in lower case.
fn accelerator(shortcut: Shortcut) -> KeyAccelerator {
    use openspindle_app::Key as K;
    let key = match shortcut.key {
        K::Char(c) => Key::Character(c.to_lowercase().collect()),
        K::Space => Key::Character(" ".into()),
        K::Escape => Key::Named(NamedKey::Escape),
        K::Enter => Key::Named(NamedKey::Enter),
        K::Delete => Key::Named(NamedKey::Delete),
        K::Backspace => Key::Named(NamedKey::Backspace),
    };
    let mut modifiers = Modifiers::empty();
    let m = shortcut.modifiers;
    modifiers.set(Modifiers::META, m.command);
    modifiers.set(Modifiers::SHIFT, m.shift);
    modifiers.set(Modifiers::ALT, m.alt);
    KeyAccelerator::new(modifiers, key)
}
