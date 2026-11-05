//! Whether a stock fits a machine.

use crate::stock::stock::Stock;

/// Whether a stock fits in the machine's work area (its X, Y and Z size).
pub fn fits_work_area(stock: &Stock, work_area: &[f64]) -> bool {
    let fits = |axis: usize, size: f64| work_area.get(axis).is_some_and(|limit| size <= *limit);
    fits(0, stock.width) && fits(1, stock.depth) && fits(2, stock.height)
}
