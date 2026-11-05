//! What the controller tells the Z1 simulator, besides what a machine is told: the console lines
//! only the simulator takes.

use openspindle_machine_contract::simulator::SimulatedBed;

/// A number to at most 4 decimals, without trailing zeros.
fn number(value: f64) -> String {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    let text = format!("{rounded}");
    if text == "-0" { "0".into() } else { text }
}

/// The bed as the simulator takes it: `sim-bed support <z> [stock <x0> <y0> <x1> <y1> <top>]`.
pub fn simulated_bed_line(bed: &SimulatedBed) -> String {
    let mut words = vec!["sim-bed".to_owned(), "support".into(), number(bed.support)];
    if let Some(stock) = bed.stock {
        words.push("stock".into());
        words.extend([stock.min[0], stock.min[1], stock.max[0], stock.max[1], stock.top].map(number));
    }
    words.join(" ")
}
