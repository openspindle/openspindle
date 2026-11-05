//! A move as a Smoothieware-style firmware's blocks run one (Block.cpp): from its entry speed up
//! to its cruise speed at a constant acceleration, on at that speed, then down to its exit speed
//! Lengths in millimetres, speeds in mm/s, times in seconds.
//!
//! Nothing of the domain imported, so the Z1 simulator can use it as it is.

/// A move's speeds and acceleration. `cruise` is the peak speed it reaches (at most its nominal
/// speed); `exit` is `cruise` for a move that stops at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trapezoid {
    pub length: f64,
    pub entry: f64,
    pub cruise: f64,
    pub exit: f64,
    pub accel: f64,
}

/// How long a move speeds up, cruises and slows down.
fn phases(&Trapezoid { length, entry, cruise, exit, accel }: &Trapezoid) -> (f64, f64, f64) {
    let speeding_up = if cruise > entry && accel > 0.0 { (cruise - entry) / accel } else { 0.0 };
    let slowing_down = if cruise > exit && accel > 0.0 { (cruise - exit) / accel } else { 0.0 };
    let speed_up = (entry + cruise) / 2.0 * speeding_up;
    let slow_down = (cruise + exit) / 2.0 * slowing_down;
    let cruised = (length - speed_up - slow_down).max(0.0);
    let cruising = if cruise > 0.0 { cruised / cruise } else { 0.0 };
    (speeding_up, cruising, slowing_down)
}

/// How long a move takes.
pub fn trapezoid_duration(r#move: &Trapezoid) -> f64 {
    let (speeding_up, cruising, slowing_down) = phases(r#move);
    speeding_up + cruising + slowing_down
}
