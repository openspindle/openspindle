//! The catalog's keyboard shortcuts (`ShellVm::shortcuts`). While a text field has the keyboard
//! only those that work while typing (Stop's) are taken; a disabled one is taken but emits
//! nothing.

use egui::{Context, KeyboardShortcut, Modifiers};
use openspindle_app::Key;
use openspindle_present::ShellVm;

use crate::Intents;

pub fn handle(ctx: &Context, vm: &ShellVm, out: &mut Intents) {
    let typing = ctx.egui_wants_keyboard_input();
    for shortcut in vm.shortcuts() {
        if typing && !shortcut.while_typing {
            continue;
        }
        let Some(key) = key(shortcut.shortcut.key) else { continue };
        let held = shortcut.shortcut.modifiers;
        let modifiers =
            Modifiers { alt: held.alt, shift: held.shift, command: held.command, ..Modifiers::NONE };
        if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key))) && shortcut.enabled {
            out.push(shortcut.command);
        }
    }
}

fn key(key: Key) -> Option<egui::Key> {
    match key {
        Key::Char(c) => egui::Key::from_name(&c.to_string()),
        Key::Escape => Some(egui::Key::Escape),
        Key::Enter => Some(egui::Key::Enter),
        Key::Space => Some(egui::Key::Space),
        Key::Delete => Some(egui::Key::Delete),
        Key::Backspace => Some(egui::Key::Backspace),
    }
}
