//! Reusable line / arc curvature transitions. Lengths are in logical px
//! (or consistently in units of the arc radius); the two sides fit
//! independently. No transition is allocated on a side without a flat.
pub(super) fn fit_length(requested: f64, flat: f64) -> f64 {
    requested.max(0.0).min(flat.max(0.0))
}
/// Convert curvature-ramp lengths to fractions of the complete quarter turn.
/// The middle has constant curvature 1/r; each smooth ramp contributes
/// half its length to the integrated turn angle.
pub(super) fn quarter_fractions(radius: f64, before: f64, after: f64) -> (f64, f64) {
    let total = std::f64::consts::FRAC_PI_2 * radius + (before + after) * 0.5;
    (before / total, after / total)
}
/// Integral of smoothstep curvature: zero curvature and zero curvature
/// derivative at the straight end, unit curvature at the circular end.
pub(super) fn ramp_integral(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (1.0 - 0.5 * t)
}
/// C2 envelope for additional local shape deformation. It does not
/// introduce a curvature step at a line-to-curve join.
pub(crate) fn smoother(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (10.0 + t * (-15.0 + 6.0 * t))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_flat_budgets() {
        assert_eq!(fit_length(24.0, 50.0), 24.0);
        assert_eq!(fit_length(24.0, 5.0), 5.0);
        assert_eq!(fit_length(24.0, 0.0), 0.0);
        let (a, b) = quarter_fractions(27.0, 24.0, 0.0);
        assert!(a > 0.0 && b == 0.0);
        let (a, b) = quarter_fractions(27.0, 24.0, 24.0);
        assert_eq!(a, b);
        assert!((ramp_integral(1.0) - 0.5).abs() < 1e-12);
    }
}
