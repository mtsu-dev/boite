//! The sums that the scenes have in common.

pub fn sin(angle: f64) -> f64 {
    angle.sin()
}

pub fn cos(angle: f64) -> f64 {
    angle.cos()
}

pub fn exp(of: f64) -> f64 {
    of.exp()
}

pub fn square(of: f64) -> f64 {
    of * of
}

/// Between nothing and all.
pub fn some(of: f64) -> f64 {
    of.clamp(0.0, 1.0)
}

/// The same, slow at both ends.
pub fn smooth(of: f64) -> f64 {
    let of = some(of);
    of * of * (3.0 - 2.0 * of)
}

/// Begins again after that much.
pub fn wrap(of: f64, after: f64) -> f64 {
    of.rem_euclid(after)
}

/// As many numbers from zero.
pub fn count(many: usize) -> impl DoubleEndedIterator<Item = f64> + Clone + ExactSizeIterator {
    (0..many as u32).map(f64::from)
}
