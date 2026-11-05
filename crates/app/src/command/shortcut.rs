//! Keyboard shortcuts: the keys and modifiers a catalog entry has, and how a menu shows them.

use std::fmt;

/// A key a shortcut presses, as the platform names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// An uppercase ASCII letter, a digit or a punctuation key such as `,`.
    Char(char),
    Escape,
    Enter,
    Space,
    Delete,
    Backspace,
}

/// The modifiers a shortcut holds. `command` is ⌘ on macOS and Ctrl elsewhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A keyboard shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Shortcut {
    /// ⌘ (Ctrl) and `key`.
    pub const fn command(key: Key) -> Self {
        Self { key, modifiers: Modifiers { command: true, shift: false, alt: false } }
    }

    /// ⌘ (Ctrl), Shift and `key`.
    pub const fn command_shift(key: Key) -> Self {
        Self { key, modifiers: Modifiers { command: true, shift: true, alt: false } }
    }

    /// How a menu shows it: `⇧⌘Z` on macOS, `Ctrl+Shift+Z` elsewhere.
    pub fn label(&self, mac: bool) -> String {
        let key = match self.key {
            Key::Char(c) => c.to_string(),
            Key::Escape => if mac { "⎋" } else { "Esc" }.to_owned(),
            Key::Enter => if mac { "↩" } else { "Enter" }.to_owned(),
            Key::Space => "Space".to_owned(),
            Key::Delete => if mac { "⌦" } else { "Del" }.to_owned(),
            Key::Backspace => if mac { "⌫" } else { "Backspace" }.to_owned(),
        };
        let m = self.modifiers;
        if mac {
            let mut out = String::new();
            if m.alt {
                out.push('⌥');
            }
            if m.shift {
                out.push('⇧');
            }
            if m.command {
                out.push('⌘');
            }
            out + &key
        } else {
            let mut parts: Vec<&str> = Vec::new();
            if m.command {
                parts.push("Ctrl");
            }
            if m.alt {
                parts.push("Alt");
            }
            if m.shift {
                parts.push("Shift");
            }
            parts.push(&key);
            parts.join("+")
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label(cfg!(target_os = "macos")))
    }
}
