//! The Prepare page's selection, the tree's search, Show all and the design rules' results:
//! view state, no undo step, nothing sent anywhere.

// The core's own types and imports (`Core`, `Event`, the ports and the state).
use super::*;
use openspindle_ports::FlowReason;

impl Core {
    pub(super) fn prepare(&mut self, cmd: PrepareCmd) {
        let prepare = &mut self.state.prepare;
        // Selecting anything else, or nothing, drops the face, edge or vertex selected.
        if matches!(cmd, PrepareCmd::Select { .. } | PrepareCmd::ClearSelection) {
            prepare.entity = None;
        }
        match cmd {
            PrepareCmd::SelectEntity(Some(entity)) => {
                let node = entity.entity.node_ref();
                prepare.selection = vec![ItemRef::Node { setup: entity.setup.clone(), node }];
                prepare.entity = Some(entity);
            }
            PrepareCmd::SelectEntity(None) => prepare.entity = None,
            PrepareCmd::Select { items, mode } => match mode {
                SelectMode::Replace => prepare.selection = items,
                SelectMode::Extend => {
                    for item in items {
                        if !prepare.selection.contains(&item) {
                            prepare.selection.push(item);
                        }
                    }
                }
                SelectMode::Toggle => {
                    for item in items {
                        match prepare.selection.iter().position(|selected| selected == &item) {
                            Some(index) => {
                                prepare.selection.remove(index);
                            }
                            None => prepare.selection.push(item),
                        }
                    }
                }
            },
            PrepareCmd::ClearSelection => prepare.selection.clear(),
            PrepareCmd::Search(text) => prepare.search = text,
            PrepareCmd::DesignRules(shown) => prepare.design_rules = shown,
            PrepareCmd::ShowAll { setup: plate, shown } => self.show_all(&plate, shown),
            PrepareCmd::Arrange(_) | PrepareCmd::MoveAlong(_) | PrepareCmd::SnapToPoints(_) => {
                self.arrange(cmd)
            }
            PrepareCmd::UseMachine { .. } | PrepareCmd::AddModel { .. } => self.setup_assembly(cmd),
            PrepareCmd::ReadSetupAnchors(plate) => self.read_setup_anchors_start(plate),
            PrepareCmd::GoToCoordinate(coordinate) => self.go_to_coordinate(&coordinate),
            PrepareCmd::Pick(_) | PrepareCmd::PickAt { .. } | PrepareCmd::PickHover(_) => self.picking(cmd),
        }
        self.picking_follows_selection();
    }

    /// Shows or hides the setup's fixtures and operations in the views (stock and parts show as
    /// the views' Visibility says).
    fn show_all(&mut self, plate: &SetupId, shown: bool) {
        let Some(outline) = self.state.workspace.outline.setup(plate).cloned() else {
            return self.refuse_with(FlowReason::SetupGone);
        };
        let fixtures = outline.assembly.root.as_ref().map(|root| root.fixtures()).unwrap_or_default();
        let mut items: Vec<ItemRef> = fixtures
            .iter()
            .map(|fixture| ItemRef::Node { setup: plate.clone(), node: fixture.node.clone() })
            .collect();
        items.extend(
            outline.operations.iter().map(|operation| ItemRef::Operation {
                setup: plate.clone(),
                operation: operation.id.clone(),
            }),
        );
        let hidden = &mut self.state.view.hidden;
        hidden.retain(|item| item.setup() != plate);
        if !shown {
            hidden.extend(items);
        }
    }
}
