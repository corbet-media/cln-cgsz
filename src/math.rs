//! Deterministic transcendental math helpers shared with `cstt-cut`.
//!
//! All operations use `cstt_cut::math` (`+ - * /` and IEEE-754 exact `floor` / `round` only)
//! so WAV and PNG bytes match bit-for-bit across hosts.

use std::f64::consts::LN_2;

pub use cstt_cut::math::{cos_turns, exp, ln, log10, pow10, powf, sin_turns};

/// Smooth soft-saturation `tanh(x)` computed via [`exp`].
pub fn tanh(x: f64) -> f64 {
    if x > 20.0 {
        return 1.0;
    }
    if x < -20.0 {
        return -1.0;
    }
    let e2 = exp(2.0 * x);
    (e2 - 1.0) / (e2 + 1.0)
}

/// Base-2 logarithm `log2(x)`.
pub fn log2(x: f64) -> f64 {
    ln(x) / LN_2
}

/// `2^x` computed deterministically via [`exp`].
pub fn pow2(x: f64) -> f64 {
    exp(x * LN_2)
}
