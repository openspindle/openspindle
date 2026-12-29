//! What the widgets ask for during a frame, applied after they have drawn.

use openspindle_app::Command;

/// The commands emitted this frame, in order. Widgets only push; the root takes them all once
/// the frame is drawn.
#[derive(Debug, Default)]
pub struct Intents {
    commands: Vec<Command>,
}

impl Intents {
    pub fn push(&mut self, command: Command) {
        self.commands.push(command);
    }

    /// Pushes each of `commands`, in order.
    pub fn extend(&mut self, commands: impl IntoIterator<Item = Command>) {
        self.commands.extend(commands);
    }

    /// The commands pushed since the last take, leaving none.
    pub fn take(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.commands)
    }

    /// How many commands were pushed since the last take.
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}
