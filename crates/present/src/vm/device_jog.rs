//! The Device Jog card's view models (P07).

use openspindle_ports::Axis;

use super::{ActionVm, HeaderVm, SelectFieldVm, ToggleGroupVm, ToggleVm};

/// The jog card: its buttons jog at the step and speed chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct JogVm {
    /// "Jog".
    pub header: HeaderVm,
    /// "Home", with its icon: the pad's top-left button.
    pub home: ActionVm,
    pub buttons: Vec<JogButtonVm>,
    /// "Step (mm)": the steps within the machine's limits ("0.010"), each choosing itself.
    pub step_label: &'static str,
    pub steps: ToggleGroupVm,
    /// "Jog Speed": shares of the axes' maximum rate ("10%"), each choosing itself.
    pub speed: SelectFieldVm,
    /// "Go to": up to the clearance, then over to the target. Each target is a button
    /// ("Origin", its tooltip "Move Z to clearance, then XY to Origin.").
    pub go_to_label: &'static str,
    pub clearance: ActionVm,
    pub origin: ActionVm,
    pub anchor_1: ActionVm,
    pub anchor_2: ActionVm,
    /// "Start", before Pick: picks where the flow's operation starts, to move to; None on the
    /// Device page.
    pub start: Option<ActionVm>,
    /// "Pick", the last Go to button: picks a point in the 3D view to move to (an interactive
    /// flow's Position step); None on the Device page.
    pub pick: Option<ActionVm>,
    /// Pick's tooltip while it is available.
    pub pick_tooltip: &'static str,
    /// "Keyboard Jogging", the pad's centre button, pressed while on: off at every start; on, the
    /// arrow keys and Page Up and Down jog.
    pub keys: ToggleVm,
}

/// Where a jog button sits, which is also the key that presses it: the XY pad's middle column
/// top and bottom (the arrow keys Up and Down), its middle row's ends (Left and Right), the Z
/// pad's top and bottom (Page Up and Page Down).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JogKey {
    Up,
    Down,
    Left,
    Right,
    ZUp,
    ZDown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JogButtonVm {
    /// Its text's colour.
    pub axis: Axis,
    /// Its place, and its key. Y+ is Down, or Up when the machine's control layout says Y+ is up.
    pub key: JogKey,
    /// "X+", "X−": the jog at the step and speed chosen, explained by "Jog X Positive" (the
    /// reason while it is unavailable).
    pub action: ActionVm,
}

impl JogVm {
    /// The jog button `key` presses.
    pub fn button(&self, key: JogKey) -> Option<&JogButtonVm> {
        self.buttons.iter().find(|button| button.key == key)
    }

    /// The Go to buttons in their order: the targets, Start, then Pick (pressed while it
    /// picks), each explained by its tooltip.
    pub fn go_to(&self) -> Vec<ActionVm> {
        let mut buttons: Vec<ActionVm> =
            [&self.clearance, &self.origin, &self.anchor_1, &self.anchor_2].into_iter().cloned().collect();
        buttons.extend(self.start.clone());
        buttons.extend(self.pick.clone().map(|pick| match pick.tooltip {
            Some(_) => pick,
            None => pick.with_tooltip(self.pick_tooltip),
        }));
        buttons
    }
}
