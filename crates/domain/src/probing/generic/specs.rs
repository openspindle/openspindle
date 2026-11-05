//! A machine's ranges and defaults for the generic methods.

use crate::probing::strategy::MachineProbing;
use crate::probing::tasks::inspection::params::InspectionSpecs;
use crate::probing::tasks::outline::params::OutlineSpecs;
use crate::probing::tasks::single_surface::params::SingleSurfaceSpecs;

/// A machine's ranges and defaults for the generic methods, by method id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GenericSpecs {
    pub touch: SingleSurfaceSpecs,
    pub outline: OutlineSpecs,
    pub inspection: InspectionSpecs,
}

/// Those a machine gives, of the generic methods it runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PartialGenericSpecs {
    pub touch: Option<SingleSurfaceSpecs>,
    pub outline: Option<OutlineSpecs>,
    pub inspection: Option<InspectionSpecs>,
}

impl From<GenericSpecs> for PartialGenericSpecs {
    fn from(specs: GenericSpecs) -> Self {
        Self { touch: Some(specs.touch), outline: Some(specs.outline), inspection: Some(specs.inspection) }
    }
}

/// A generic method, by its id (`keyof GenericSpecs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenericMethodId {
    Touch,
    Outline,
    Inspection,
}

/// The specs of one generic method, as a machine gives them.
pub trait GenericMethodSpecs: Clone + Default {
    const ID: GenericMethodId;
    fn of(specs: &PartialGenericSpecs) -> Option<&Self>;
}

impl GenericMethodSpecs for SingleSurfaceSpecs {
    const ID: GenericMethodId = GenericMethodId::Touch;
    fn of(specs: &PartialGenericSpecs) -> Option<&Self> {
        specs.touch.as_ref()
    }
}

impl GenericMethodSpecs for OutlineSpecs {
    const ID: GenericMethodId = GenericMethodId::Outline;
    fn of(specs: &PartialGenericSpecs) -> Option<&Self> {
        specs.outline.as_ref()
    }
}

impl GenericMethodSpecs for InspectionSpecs {
    const ID: GenericMethodId = GenericMethodId::Inspection;
    fn of(specs: &PartialGenericSpecs) -> Option<&Self> {
        specs.inspection.as_ref()
    }
}

/// Whether a machine gives a generic method the ranges and defaults it runs with.
pub fn has_specs(machine: &MachineProbing, id: GenericMethodId) -> bool {
    match id {
        GenericMethodId::Touch => machine.specs.touch.is_some(),
        GenericMethodId::Outline => machine.specs.outline.is_some(),
        GenericMethodId::Inspection => machine.specs.inspection.is_some(),
    }
}

/// A generic method's ranges and defaults on a machine it runs on (`has_specs`), as a machine
/// performs strategies only with the generic methods it runs (`strategy_methods`). On a machine
/// that gives none, which never runs it, empty specs.
pub fn specs_of<S: GenericMethodSpecs>(machine: &MachineProbing) -> S {
    S::of(&machine.specs).cloned().unwrap_or_default()
}
