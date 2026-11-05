//! The Z1 simulator, which listens only on the loopback address.

use serde::{Deserialize, Serialize};

use crate::primitives::is_coordinate;

/// A device on this computer: the Z1 simulator. A machine is never there.
pub fn is_simulator(host: &str) -> bool {
    host.starts_with("127.")
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimulatedStock {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub top: f64,
}

/// What is on the simulator's bed, as the setup it runs positions it, in machine coordinates
/// (Z where the probe's tip meets it): the stock's box, else what carries it, the bed or a
/// wasteboard. The simulator probes against it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimulatedBed {
    pub stock: Option<SimulatedStock>,
    pub support: f64,
}

impl SimulatedBed {
    pub fn is_valid(&self) -> bool {
        is_coordinate(self.support)
            && self.stock.is_none_or(|stock| {
                stock.min.iter().chain(&stock.max).all(|value| is_coordinate(*value))
                    && is_coordinate(stock.top)
            })
    }
}
