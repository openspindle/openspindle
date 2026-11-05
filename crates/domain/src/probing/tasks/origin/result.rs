//! Where a finished 3D probing found its corner or centre, from the contacts the machine
//! reported, to keep as an anchor.

use crate::operations::operation::{Operation, OperationSource, ProbingSource};
use crate::probing::tasks::origin::params::{
    OriginParams, OriginStrategy, corner_inward, finds_corner, sets_work_xy, sets_work_z,
};
use crate::setup::setup::Setup;
use crate::workspace::workspace::WorkspaceState;

/// Where a 3D probing of setup `setup_id` found its corner or centre, machine X and Y, from the
/// contacts the machine reported: None unless the
/// setup has one such probing, it reported every contact, and set both work X0 and Y0.
pub fn found_anchor(state: &WorkspaceState, plate_id: &str, contacts: &[[f64; 3]]) -> Option<[f64; 2]> {
    let plate = state.setups.iter().find(|item| item.id == plate_id)?;
    let mut origins = plate.operations.iter().filter_map(|operation| match &operation.source {
        OperationSource::Probing(ProbingSource::Origin(source)) => Some((operation, source)),
        _ => None,
    });
    // The contacts do not say which operation made them: only a setup with one is answered.
    let (operation, source) = origins.next()?;
    if origins.next().is_some() {
        return None;
    }
    let ball = probe_ball(state, plate, operation, source.probe)?;
    found_position(&source.params, ball, contacts)
}

/// The diameter of the library tool the setup's table holds for the operation's probe number.
pub fn probe_ball(state: &WorkspaceState, plate: &Setup, operation: &Operation, probe: i64) -> Option<f64> {
    let number = operation
        .tools
        .iter()
        .find(|binding| binding.local == Some(probe))
        .map_or(Some(probe), |binding| binding.setup)?;
    let tool_id = plate.tools.iter().find(|tool| tool.number == Some(number))?.tool_id.as_deref()?;
    state.tools.iter().find(|tool| tool.id == tool_id)?.diameter
}

/// What the routine found from its contacts with a ball of `ball_diameter` mm, in the order it makes them:
/// two touches on a top, then on each side a touch and a slower one, the second of each counting
/// (`originResult`, `foundPosition`).
pub fn found_position(params: &OriginParams, ball_diameter: f64, contacts: &[[f64; 3]]) -> Option<[f64; 2]> {
    let radius = ball_diameter / 2.0;
    let pair = |index: usize| contacts.get(index + 1);
    let mut next = 0;
    if sets_work_z(params.strategy) {
        next += 2;
    }
    let mut origin = [None, None];
    if finds_corner(params.strategy) {
        let inward = corner_inward(params.corner);
        let toward = match params.strategy {
            OriginStrategy::OutsideCorner => 1.0,
            _ => -1.0,
        };
        for (axis, value) in origin.iter_mut().enumerate() {
            if let Some(touch) = pair(next) {
                *value = Some(touch[axis] + toward * inward[axis] * radius);
            }
            next += 2;
        }
    } else {
        let centred = sets_work_xy(params.strategy, params.axes);
        for (axis, value) in origin.iter_mut().enumerate() {
            if !centred[axis] {
                continue;
            }
            if let (Some(minus), Some(plus)) = (pair(next), pair(next + 2)) {
                *value = Some((minus[axis] + plus[axis]) / 2.0);
            }
            next += 4;
        }
    }
    match (contacts.len() >= next, origin) {
        (true, [Some(x), Some(y)]) => Some([x, y]),
        _ => None,
    }
}
