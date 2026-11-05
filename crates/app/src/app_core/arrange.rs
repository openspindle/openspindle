//! Arranging in the 3D view: the Move tool, Move along and snapping. View state, no undo step;
//! moves and grounding are the edits of occurrences the ui sends (`OccurrenceEdit::Move`, `OccurrenceEdit::Flags`). The
//! gesture's own state stays in ui.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use crate::command::ArrangeTool;

impl Core {
    pub(super) fn arrange(&mut self, cmd: PrepareCmd) {
        let prepare = &mut self.state.prepare;
        match cmd {
            PrepareCmd::Arrange(ArrangeTool::Move) => prepare.arrange = ArrangeTool::Move,
            PrepareCmd::Arrange(ArrangeTool::None) => prepare.arrange = ArrangeTool::None,
            PrepareCmd::MoveAlong(axes) => prepare.move_along = axes,
            PrepareCmd::SnapToPoints(snap) => prepare.snap = snap,
            PrepareCmd::Select { .. }
            | PrepareCmd::ClearSelection
            | PrepareCmd::Search(_)
            | PrepareCmd::ShowAll { .. }
            | PrepareCmd::DesignRules(_)
            | PrepareCmd::UseMachine { .. }
            | PrepareCmd::AddModel { .. }
            | PrepareCmd::ReadSetupAnchors(_)
            | PrepareCmd::GoToCoordinate(_)
            | PrepareCmd::Pick(_)
            | PrepareCmd::PickAt { .. }
            | PrepareCmd::PickHover(_)
            | PrepareCmd::SelectEntity(_) => {}
        }
    }
}
