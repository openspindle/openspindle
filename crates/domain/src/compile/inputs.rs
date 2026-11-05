//! What a setup's program is made of, and so what identifies it.
//!
//! `compile_setup`, the compiler's diagnostics, the operation, tool and setup stages and the
//! design rules read only the setup as [`compiled_view`] gives it, the project's tools and the
//! rule settings: those are the program's identity, and a plan key that hashes them names one
//! program. The setup's part is left out where nothing is placed on it: only the reference stage
//! (`ReferenceStage`) reads it, and it is checked apart from the program, so moving or replacing
//! the part never makes the same program again.

use std::borrow::Cow;

use crate::setup::setup::Setup;

/// The setup as compiling reads it: without its part occurrence, where nothing is placed on it.
pub fn compiled_view(plate: &Setup) -> Cow<'_, Setup> {
    let Some(part) = plate.assembly.part.clone() else { return Cow::Borrowed(plate) };
    let on_part = plate.assembly.occurrences().into_iter().any(|member| {
        member
            .relation
            .as_ref()
            .is_some_and(|relation| relation.references().iter().any(|point| point.occurrence == part))
    });
    if plate.assembly.find(&part).is_none() || on_part {
        return Cow::Borrowed(plate);
    }
    let mut setup = plate.assembly.clone();
    setup.remove(&part);
    setup.part = None;
    Cow::Owned(Setup { assembly: setup, ..plate.clone() })
}
