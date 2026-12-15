//! Shared liquid mode-selector geometry in logical pixels.
//! Keep the constants and distance law in glass.wgsl in sync.
use crate::geometry::{Curve, HorizontalSection, smoothing};
pub const HEIGHT: f32 = 54.0;
pub const DURATION: f32 = 0.440;
pub const MERGE_DURATION: f32 = crate::animation::LIST_EXPAND_SECONDS;
// Both directions sample the same height and content tracks.
pub fn merge_extra(list_height: f32) -> f32 {
    ((list_height - HEIGHT) * 0.035).clamp(0.0, 8.0)
}
pub fn merge_height_with_extra(t: f32, list_height: f32, extra: f32) -> f32 {
    crate::animation::list_height(HEIGHT, list_height, extra, t)
}
pub fn merge_list_alpha(t: f32) -> f32 {
    crate::animation::list_reveal(t)
}
/// Use the same analytic edge at both ends of a compact mode morph.
/// The sampled liquid contour is needed only during its deformation.
pub fn compact_render_weight(p: f32) -> f32 {
    smooth(0.0, 0.12, p) * (1.0 - smooth(0.88, 1.0, p))
}
// Opt-in diagnostic only: freeze the morph at a reproducible phase.
pub fn debug_phase() -> Option<f32> {
    std::env::var("HKS_MODE_DEBUG_PHASE")
        .ok()?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0))
}
pub const BLUR_LEVELS: u8 = 6;
pub const SCOPE_ICON_DURATION: f32 = 0.100;

/// Independent header-symbol blend. Four weights include All (magnifier).
/// Retarget from the last rendered state instead of restarting an outgoing
/// icon at full opacity when Tab is pressed again.
pub(crate) struct ScopeIconBlend {
    pub weights: [f32; 4],
    from: [f32; 4],
    target: usize,
    started: Option<std::time::Instant>,
}
impl Default for ScopeIconBlend {
    fn default() -> Self {
        Self {
            weights: [1.0, 0.0, 0.0, 0.0],
            from: [1.0, 0.0, 0.0, 0.0],
            target: 0,
            started: None,
        }
    }
}
impl ScopeIconBlend {
    pub fn animating(&self) -> bool {
        self.started.is_some()
    }
    pub fn retarget(&mut self, target: usize, now: std::time::Instant) {
        let target = target.min(3);
        if self.target == target {
            return;
        }
        self.from = self.weights;
        self.target = target;
        self.started = Some(now);
    }
    pub fn tick(&mut self, now: std::time::Instant) -> bool {
        let Some(start) = self.started else {
            return false;
        };
        let p = (now.saturating_duration_since(start).as_secs_f32() / SCOPE_ICON_DURATION)
            .clamp(0.0, 1.0);
        let t = smooth(0.0, 1.0, p);
        self.weights = std::array::from_fn(|i| {
            let dest = if i == self.target { 1.0 } else { 0.0 };
            self.from[i] + (dest - self.from[i]) * t
        });
        if p >= 1.0 {
            self.started = None;
        }
        true
    }
}
#[cfg(test)]
mod scope_icon_blend_tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn simultaneous_fade_has_exact_endpoints() {
        let now = Instant::now();
        let mut b = ScopeIconBlend::default();
        b.retarget(1, now);
        assert_eq!(b.weights, [1.0, 0.0, 0.0, 0.0]);
        assert!(b.tick(now + Duration::from_millis(50)));
        assert!(b.weights[0] > 0.49 && b.weights[0] < 0.51);
        assert!(b.weights[1] > 0.49 && b.weights[1] < 0.51);
        b.tick(now + Duration::from_millis(100));
        assert_eq!(b.weights, [0.0, 1.0, 0.0, 0.0]);
        assert!(!b.animating());
    }
    #[test]
    fn interrupted_blend_preserves_current_weights() {
        let now = Instant::now();
        let mut b = ScopeIconBlend::default();
        b.retarget(1, now);
        let mid = now + Duration::from_millis(40);
        b.tick(mid);
        let before = b.weights;
        b.retarget(3, mid);
        assert_eq!(before, b.weights);
        b.tick(mid);
        assert_eq!(before, b.weights);
        b.tick(mid + Duration::from_millis(50));
        assert!((b.weights.iter().sum::<f32>() - 1.0).abs() < 0.00001);
        b.tick(mid + Duration::from_millis(100));
        assert_eq!(b.weights, [0.0, 0.0, 0.0, 1.0]);
        assert!(!b.animating());
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
// Reserve the same mode group at the fixed 540px width as at 580px.
// Only unusually small test surfaces scale the buttons and their offsets.
pub fn unit(w: f32) -> f32 {
    (w / crate::config::LAUNCHER_WIDTH as f32).clamp(0.0, 1.0)
}
// Approved V14 preview: shape-preserving cubic tracks and temporal filter.
fn raw_width(p: f32) -> f32 {
    if p <= 0.15 {
        let q = ((p - 0.0) / 0.15).clamp(0.0, 1.0);
        return 0.0 + q * (0.0 + q * (26.349_207 + q * -6.3492063));
    }
    if p <= 0.3 {
        let q = ((p - 0.15) / 0.15).clamp(0.0, 1.0);
        return 20.0 + q * (33.650_795 + q * (154.933 + q * -82.583_786));
    }
    if p <= 0.43 {
        let q = ((p - 0.3) / 0.13).clamp(0.0, 1.0);
        return 126.0 + q * (82.996_7 + q * (57.845_787 + q * -64.842_48));
    }
    if p <= 0.55 {
        let q = ((p - 0.43) / 0.12).clamp(0.0, 1.0);
        return 202.0 + q * (3.8407547 + q * (-1.6815093 + q * -0.1592453));
    }
    if p <= 0.74 {
        let q = ((p - 0.55) / 0.19).clamp(0.0, 1.0);
        return 204.0 + q * (0.0 + q * (-54.0 + q * 36.0));
    }
    if p <= 1.0 {
        let q = ((p - 0.74) / 0.26).clamp(0.0, 1.0);
        return 186.0 + q * (0.0 + q * (0.0 + q * 0.0));
    }
    186.0
}
fn raw_x0(p: f32) -> f32 {
    if p <= 0.15 {
        let q = ((p - 0.0) / 0.15).clamp(0.0, 1.0);
        return -107.0 + q * (0.0 + q * (-3.5625 + q * 0.5625));
    }
    if p <= 0.3 {
        let q = ((p - 0.15) / 0.15).clamp(0.0, 1.0);
        return -110.0 + q * (-5.4375 + q * (-53.682_87 + q * 30.120_367));
    }
    if p <= 0.43 {
        let q = ((p - 0.3) / 0.13).clamp(0.0, 1.0);
        return -139.0 + q * (-19.449_848 + q * (-9.100_304 + q * 12.550_152));
    }
    if p <= 0.55 {
        let q = ((p - 0.43) / 0.12).clamp(0.0, 1.0);
        return -155.0 + q * (0.0 + q * (1.438_178 + q * -0.4381779));
    }
    if p <= 0.68 {
        let q = ((p - 0.55) / 0.13).clamp(0.0, 1.0);
        return -154.0 + q * (1.691974 + q * (8.616_052 + q * -6.308026));
    }
    if p <= 0.83 {
        let q = ((p - 0.68) / 0.15).clamp(0.0, 1.0);
        return -150.0 + q * (0.0 + q * (-6.0 + q * 4.0));
    }
    if p <= 1.0 {
        let q = ((p - 0.83) / 0.17).clamp(0.0, 1.0);
        return -152.0 + q * (0.0 + q * (0.2645833 + q * 0.7354167));
    }
    -151.0
}
fn raw_x1(p: f32) -> f32 {
    if p <= 0.15 {
        let q = ((p - 0.0) / 0.15).clamp(0.0, 1.0);
        return -65.0 + q * (0.0 + q * (-3.5625 + q * 0.5625));
    }
    if p <= 0.3 {
        let q = ((p - 0.15) / 0.15).clamp(0.0, 1.0);
        return -68.0 + q * (-5.4375 + q * (-65.108_47 + q * 41.545_967));
    }
    if p <= 0.43 {
        let q = ((p - 0.3) / 0.13).clamp(0.0, 1.0);
        return -97.0 + q * (-9.547_661 + q * (1.0953218 + q * 2.4523391));
    }
    if p <= 0.55 {
        let q = ((p - 0.43) / 0.12).clamp(0.0, 1.0);
        return -103.0 + q * (0.0 + q * (13.4522293 + q * -5.4522293));
    }
    if p <= 0.66 {
        let q = ((p - 0.55) / 0.11).clamp(0.0, 1.0);
        return -95.0 + q * (9.668_79 + q * (22.662_42 + q * -18.331_211));
    }
    if p <= 0.76 {
        let q = ((p - 0.66) / 0.1).clamp(0.0, 1.0);
        return -81.0 + q * (0.0 + q * (-7.7275542 + q * 3.727_554));
    }
    if p <= 0.89 {
        let q = ((p - 0.76) / 0.13).clamp(0.0, 1.0);
        return -85.0 + q * (-5.5541796 + q * (-6.8916409 + q * 6.4458204));
    }
    if p <= 1.0 {
        let q = ((p - 0.89) / 0.11).clamp(0.0, 1.0);
        return -91.0 + q * (0.0 + q * (0.7564103 + q * 1.2435897));
    }
    -89.0
}
fn raw_x2(p: f32) -> f32 {
    if p <= 0.15 {
        let q = ((p - 0.0) / 0.15).clamp(0.0, 1.0);
        return -27.0 + q * (0.0 + q * (-3.7826087 + q * 0.7826087));
    }
    if p <= 0.3 {
        let q = ((p - 0.15) / 0.15).clamp(0.0, 1.0);
        return -30.0 + q * (-5.2173913 + q * (-47.428_72 + q * 32.646_11));
    }
    if p <= 0.43 {
        let q = ((p - 0.3) / 0.13).clamp(0.0, 1.0);
        return -50.0 + q * (-1.851632 + q * (0.7032641 + q * 0.148368));
    }
    if p <= 0.55 {
        let q = ((p - 0.43) / 0.12).clamp(0.0, 1.0);
        return -51.0 + q * (0.0 + q * (14.906_688 + q * -5.9066874));
    }
    if p <= 0.7 {
        let q = ((p - 0.55) / 0.15).clamp(0.0, 1.0);
        return -42.0 + q * (15.116_641 + q * (41.766_72 + q * -32.883_358));
    }
    if p <= 0.81 {
        let q = ((p - 0.7) / 0.11).clamp(0.0, 1.0);
        return -18.0 + q * (0.0 + q * (-4.6363636 + q * 1.6363636));
    }
    if p <= 0.92 {
        let q = ((p - 0.81) / 0.11).clamp(0.0, 1.0);
        return -21.0 + q * (-4.3636364 + q * (-15.272_727 + q * 11.636_364));
    }
    if p <= 1.0 {
        let q = ((p - 0.92) / 0.08).clamp(0.0, 1.0);
        return -29.0 + q * (0.0 + q * (0.708134 + q * 1.291866));
    }
    -27.0
}
fn track_width(p: f32) -> f32 {
    let h = 0.045 * smooth(0.0, 0.12, p) * smooth(0.0, 0.12, 1.0 - p);
    raw_width(p - h) * 0.25 + raw_width(p) * 0.5 + raw_width(p + h) * 0.25
}
fn track_x0(p: f32) -> f32 {
    let h = 0.045 * smooth(0.0, 0.12, p) * smooth(0.0, 0.12, 1.0 - p);
    raw_x0(p - h) * 0.25 + raw_x0(p) * 0.5 + raw_x0(p + h) * 0.25
}
fn track_x1(p: f32) -> f32 {
    let h = 0.045 * smooth(0.0, 0.12, p) * smooth(0.0, 0.12, 1.0 - p);
    raw_x1(p - h) * 0.25 + raw_x1(p) * 0.5 + raw_x1(p + h) * 0.25
}
fn track_x2(p: f32) -> f32 {
    let h = 0.045 * smooth(0.0, 0.12, p) * smooth(0.0, 0.12, 1.0 - p);
    raw_x2(p - h) * 0.25 + raw_x2(p) * 0.5 + raw_x2(p + h) * 0.25
}
pub fn main_width(w: f32, p: f32) -> f32 {
    w - track_width(p) * unit(w)
}
pub fn center(w: f32, p: f32, i: usize) -> f32 {
    w + (match i {
        0 => track_x0(p),
        1 => track_x1(p),
        _ => track_x2(p),
    }) * unit(w)
}
// The leading lobe briefly narrows horizontally as it is pulled away,
// while the trailing lobes start flattened and inflate independently.
// Both axes settle to the original V14 endpoints, with no vertical overshoot.
pub fn radius_y(p: f32, i: usize) -> f32 {
    match i {
        0 => 27.0 - 1.6 * smooth(0.22, 0.40, p) * (1.0 - smooth(0.43, 0.68, p)),
        1 => 20.0 + 7.0 * smooth(0.34, 0.66, p),
        _ => 17.0 + 10.0 * smooth(0.40, 0.78, p),
    }
}
pub fn radius_x(w: f32, p: f32, i: usize) -> f32 {
    let v = match i {
        0 => 26.5 - 3.5 * smooth(0.18, 0.43, p) * (1.0 - smooth(0.43, 0.70, p)),
        1 => 29.0 - 7.5 * smooth(0.22, 0.52, p) + 5.0 * smooth(0.52, 0.80, p),
        _ => 29.5 - 10.5 * smooth(0.28, 0.60, p) + 7.5 * smooth(0.60, 0.91, p),
    };
    v * unit(w)
}
pub fn icon_alpha(p: f32, i: usize) -> f32 {
    let lag = i as f32 * 0.035;
    smooth(0.50 + lag, 0.83 + lag, p)
}
pub fn icon_blur(p: f32, i: usize) -> f32 {
    let lag = i as f32 * 0.035;
    (1.0 - smooth(0.60 + lag, 0.91 + lag, p)) * BLUR_LEVELS as f32
}
pub fn input_right(w: f32, p: f32) -> f32 {
    main_width(w, p) - 10.0
}

// The result panel grows in both axes while its right edge absorbs the
// three stationary lobes. This is separate from the compact extraction.
pub fn merge_shape(w: f32, t: f32) -> [f32; 4] {
    // Retain the approved absorption path, but start and finish at rest.
    // Reparameterize all four tracks together to preserve their relative timing.
    let t = smooth(0.0, 1.0, t);
    let width = w - (w - main_width(w, 1.0)) * (1.0 - t).powf(2.6);
    // These are union participation weights, NOT circle scales.
    // Keep each button intact while the expanding body passes over it.
    // The first two can be culled after their outer edge is safely behind
    // the body's rounded corner. The last resolves into the final corner
    // over the last four logical pixels, avoiding a silhouette snap.
    let covered = |i: usize| {
        let right = center(w, 1.0, i) + radius_x(w, 1.0, i);
        1.0 - smooth(right + 32.0, right + 40.0, width)
    };
    [
        width,
        covered(0),
        covered(1),
        1.0 - smooth(w - 4.0, w, width),
    ]
}
pub fn merge_icon_alpha(w: f32, t: f32, i: usize) -> f32 {
    let width = merge_shape(w, t)[0];
    let cx = center(w, 1.0, i);
    // Keep the symbol visible until the foreground actually crosses it.
    // The glyph batch also clips its covered pixels at the moving edge.
    1.0 - smooth(cx + 7.0, cx + 18.0, width)
}
pub fn merge_icon_blur(t: f32) -> f32 {
    smooth(0.0, 0.30, t) * BLUR_LEVELS as f32
}
fn merge_body_distance(curve: &Curve, bw: f32, h: f32, x: f32, y: f32) -> f32 {
    let (hw, hh, r) = curve.panel(bw, h, 27.0);
    let px = (x - bw * 0.5).abs();
    let py = (y - h * 0.5).abs();
    let qx = px - hw + curve.span * r;
    let qy = py - hh + r;
    let mut d = (px - hw).max(py - hh);
    if qx > 0.0 && qy > 0.0 && d < 8.0 {
        for &[nx, ny, b, _] in &curve.planes {
            d = d.max(nx * qx + ny * qy - b * r);
        }
    }
    d
}
fn merge_distance(
    curve: &Curve,
    h: f32,
    shape: [f32; 4],
    centers: [f32; 3],
    rx0: f32,
    x: f32,
    y: f32,
) -> f32 {
    let mut d = merge_body_distance(curve, shape[0], h, x, y);
    let taper = smooth(0.0, 8.0, y.min(54.0 - y));
    for i in 0..3 {
        let f = shape[i + 1];
        if f <= 0.0 {
            continue;
        }
        let rx = rx0;
        let ry = 27.0;
        let q = ((x - centers[i]) / rx).hypot((y - 27.0) / ry);
        let b = (q - 1.0) * rx.min(ry);
        let k = 8.0 * taper;
        let joined = if k > 0.0001 {
            let m = (k - (d - b).abs()).max(0.0) / k;
            d.min(b) - m * m * k * 0.25
        } else {
            d.min(b)
        };
        d += (joined - d) * f;
    }
    d
}
/// Body rectangles plus the contour of the absorbing droplets. Scan only
/// the top-right band; the full-height body uses Curve::region_at.
pub fn merge_region(
    curve: &Curve,
    w: f32,
    h: f32,
    t: f32,
    dest: (i32, i32),
    scale: (f32, f32),
    [left, top]: [f32; 2],
) -> Vec<[i32; 4]> {
    let (sx, sy) = scale;
    let (dw, dh) = dest;
    if sx <= 0.0 || sy <= 0.0 || dw <= 0 || dh <= 0 {
        return Vec::new();
    }
    let shape = merge_shape(w, t);
    let mut out = curve.region_at(
        (shape[0], h),
        dest,
        scale,
        27.0,
        [left + shape[0] * sx * 0.5, top + h * sy * 0.5],
    );
    if shape[1..].iter().all(|&f| f <= 0.0) {
        return out;
    }
    let centers = [0, 1, 2].map(|i| center(w, 1.0, i));
    let rx = radius_x(w, 1.0, 0);
    let x0 = (left + (shape[0] - 48.0).max(0.0) * sx).floor().max(0.0) as i32;
    let x1 = (left + (w + 4.0) * sx).ceil().min(dw as f32) as i32;
    let y0 = top.ceil().max(0.0) as i32;
    let y1 = (top + 54.0 * sy).floor().min(dh as f32) as i32;
    let guard = 0.8 * (1.0 / sx).hypot(1.0 / sy);
    for row in y0..y1 {
        let y = (row as f32 + 0.5 - top) / sy;
        let mut run: Option<i32> = None;
        for col in x0..=x1 {
            let x = (col as f32 + 0.5 - left) / sx;
            let inside = col < x1 && merge_distance(curve, h, shape, centers, rx, x, y) <= -guard;
            match (run, inside) {
                (None, true) => run = Some(col),
                (Some(start), false) => {
                    out.push([start, row, col - start, 1]);
                    run = None;
                }
                _ => {}
            }
        }
    }
    out
}
#[cfg(test)]
mod merge_tests {
    use super::*;
    #[test]
    fn merge_endpoints_and_monotonic_body() {
        let w = 540.0;
        assert_eq!(merge_shape(w, 0.0), [354.0, 1.0, 1.0, 1.0]);
        assert_eq!(merge_shape(w, 1.0), [540.0, 0.0, 0.0, 0.0]);
        let mut old = merge_shape(w, 0.0);
        for i in 1..=100 {
            let next = merge_shape(w, i as f32 / 100.0);
            assert!(next[0] >= old[0] && next[0] <= w);
            for j in 1..4 {
                assert!(next[j] <= old[j] && next[j] >= 0.0);
            }
            old = next;
        }
    }
    #[test]
    fn exposed_buttons_keep_full_union_weight() {
        let w = 540.0;
        for i in 0..3 {
            for j in 0..=100 {
                let t = j as f32 / 100.0;
                let shape = merge_shape(w, t);
                if shape[0] < center(w, 1.0, i) - radius_x(w, 1.0, i) {
                    assert_eq!(shape[i + 1], 1.0);
                    assert_eq!(merge_icon_alpha(w, t, i), 1.0);
                }
            }
        }
        assert_eq!(merge_shape(w, 1.0), [w, 0.0, 0.0, 0.0]);
    }
    #[test]
    fn merge_tracks_have_exact_endpoints() {
        assert_eq!(
            merge_height_with_extra(0.0, 567.0, merge_extra(567.0)),
            HEIGHT
        );
        assert_eq!(
            merge_height_with_extra(1.0, 567.0, merge_extra(567.0)),
            567.0
        );
        assert_eq!(merge_list_alpha(0.0), 0.0);
        assert_eq!(merge_list_alpha(1.0), 1.0);
        assert!(merge_list_alpha(0.25) > 0.0);
        assert!((merge_list_alpha(0.5) - 0.5).abs() < 0.00001);
        let mut last = (HEIGHT, 0.0);
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let next = (
                merge_height_with_extra(t, 567.0, merge_extra(567.0)),
                merge_list_alpha(t),
            );
            assert!(next.0 >= HEIGHT && next.0 <= 575.001 && next.1 >= last.1);
            if t < crate::animation::LIST_PEAK {
                assert!(next.0 >= last.0);
            } else if t > crate::animation::LIST_PEAK + 0.01 {
                assert!(next.0 <= last.0 + 0.001);
            }
            last = next;
        }
    }
    #[test]
    fn compact_filter_has_continuous_endpoints() {
        assert_eq!(compact_render_weight(0.0), 0.0);
        assert_eq!(compact_render_weight(1.0), 0.0);
        assert_eq!(compact_render_weight(0.5), 1.0);
        assert!(compact_render_weight(0.001) < 0.001);
        assert!(compact_render_weight(0.999) < 0.001);
    }
    #[test]
    fn merge_starts_and_ends_at_rest() {
        let w = 540.0;
        let a = merge_shape(w, 0.0);
        let b = merge_shape(w, 0.001);
        let c = merge_shape(w, 0.999);
        let d = merge_shape(w, 1.0);
        for i in 0..4 {
            assert!((b[i] - a[i]).abs() < 0.01);
            assert!((d[i] - c[i]).abs() < 0.01);
        }
    }
    #[test]
    fn final_shape_is_normal_panel() {
        let c = Curve::for_height(1.0, 27.0, 400.0);
        for x in [0.0, 20.0, 200.0, 510.0, 540.0] {
            for y in [0.0, 27.0, 54.0, 200.0, 400.0] {
                assert_eq!(
                    merge_distance(
                        &c,
                        400.0,
                        merge_shape(540.0, 1.0),
                        [389.0, 451.0, 513.0],
                        26.5,
                        x,
                        y
                    ),
                    merge_body_distance(&c, 540.0, 400.0, x, y)
                );
            }
        }
    }
}

pub fn hit(w: f32, p: f32, x: f32, y: f32) -> Option<usize> {
    if p < 0.82 || w <= 0.0 {
        return None;
    }
    let cs = [0, 1, 2].map(|i| center(w, p, i));
    let ry = [0, 1, 2].map(|i| radius_y(p, i));
    let rx = [0, 1, 2].map(|i| radius_x(w, p, i));
    if (y - HEIGHT * 0.5).powi(2) > chain_field(x, cs, ry, rx, p) {
        return None;
    }
    (0..3).min_by(|&a, &b| (x - cs[a]).abs().total_cmp(&(x - cs[b]).abs()))
}

// A packed one-dimensional squared-height field, shared by GPU and Wayland.
// 2048 samples fit in 8192 bytes of the existing uniform buffer. The field
// uses the V14 preview's exact squared-height smooth max and Gaussian profile,
// not a union of overlapping two-dimensional SDFs.
pub const PROFILE_VECS: usize = 512;
const N: usize = PROFILE_VECS * 4;
const PAD: f32 = 20.0;
pub type PackedProfile = [[f32; 4]; PROFILE_VECS];

// Explicit cubic Bezier contour, parameterized by x. The two cap
// segments have vertical tangents at the tip and horizontal tangents
// at the shoulder. Interior shoulders and valleys share tangents.
// Monotone x permits a bounded inversion without a mesh or new GPU pass.
fn cubic(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
}
fn bezier_height(x: f32, xs: [f32; 4], ys: [f32; 4]) -> f32 {
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..15 {
        let t = (lo + hi) * 0.5;
        if cubic(xs[0], xs[1], xs[2], xs[3], t) < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    cubic(ys[0], ys[1], ys[2], ys[3], (lo + hi) * 0.5)
}
// A complete outer cap, not an ellipse with a distorted horizontal radius.
// The tip is softly rounded but more pointed than a semicircle.
fn cap_field(x: f32, c: f32, extent: f32, r: f32, left: bool) -> f32 {
    let q = if left { c - x } else { x - c };
    if q < 0.0 {
        return r * r;
    }
    if q >= extent {
        return -2.0 * r * (q - extent);
    }
    let y = bezier_height(
        q,
        [0.0, extent * 0.52, extent, extent],
        [r, r, r * 0.24, 0.0],
    );
    y * y
}
// The stationary part uses the shared continuous-corner profile.
// Warp only the right cap during extraction. The C2 envelope suppresses
// the Bezier contribution at the straight-to-curve join.
fn search_field(x: f32, base: &HorizontalSection<'_>, p: f32) -> f32 {
    let pull = smooth(0.13, 0.36, p) * (1.0 - smooth(0.48, 0.76, p));
    if pull <= 0.0 {
        return base.field(x);
    }
    let start = base.shoulder();
    if x <= start {
        return base.field(x);
    }
    let original = (base.right() - start).max(0.01);
    let extent = original + 4.0 * pull;
    let q = x - start;
    let original_x = start + q * original / extent;
    let curved = base.field(original_x);
    if q >= extent {
        return curved;
    }
    let tip_y = 27.0 * 0.36;
    let y = bezier_height(
        q,
        [0.0, extent * 0.52, extent, extent],
        [27.0, 27.0, tip_y, 0.0],
    );
    let blend = pull * smoothing::smoother(q / (extent * 0.60));
    curved + (y * y - curved) * blend
}
fn shoulder(x: f32, a: f32, b: f32, ra: f32, rb: f32, valley: f32) -> f32 {
    let mid = a + (b - a) * 0.47;
    let (l, r, y0, y1) = if x <= mid {
        (a, mid, ra, valley)
    } else {
        (mid, b, valley, rb)
    };
    let dx = r - l;
    bezier_height(x, [l, l + dx * 0.46, r - dx * 0.46, r], [y0, y0, y1, y1])
}
// A connected group has its own silhouette from tip to tip. Only
// after its separation phase does it interpolate back to free lobes.
fn chain_field(x: f32, cs: [f32; 3], ry: [f32; 3], rx: [f32; 3], p: f32) -> f32 {
    let mut v = -1.0e6_f32;
    let join = [1.0 - smooth(0.54, 0.69, p), 1.0 - smooth(0.65, 0.81, p)];
    for i in 0..3 {
        let r = ry[i];
        let q = (x - cs[i]).abs();
        let extent = rx[i].max(0.01);
        let free = r * r * (1.0 - (q / extent).powi(2));
        let morph = smooth(0.12, 0.32, p) * (1.0 - smooth(0.69, 0.94, p));
        let tip = cap_field(x, cs[i], extent * (1.0 + 0.20 * morph), r, x < cs[i]);
        v = v.max(free + (tip - free) * morph);
    }
    for i in 0..2 {
        if x >= cs[i] && x <= cs[i + 1] && cs[i + 1] > cs[i] {
            let valley = ry[i].min(ry[i + 1]) * 0.86;
            let y = shoulder(x, cs[i], cs[i + 1], ry[i], ry[i + 1], valley);
            // Full replacement while attached: no overlay of ellipse peaks.
            v = v + (y * y - v) * join[i];
        }
    }
    v
}
fn smax(a: f32, b: f32, k: f32) -> f32 {
    if k < 0.00001 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}
pub fn profile(curve: &Curve, w: f32, p: f32) -> PackedProfile {
    let p = if p > 0.0 && p < 1.0 {
        debug_phase().unwrap_or(p)
    } else {
        p
    };
    let step = (w + 2.0 * PAD) / (N - 1) as f32;
    let width = main_width(w, p);
    let full = curve.horizontal_section(w, HEIGHT);
    let bar = curve.horizontal_section(width, HEIGHT);
    let cs = [center(w, p, 0), center(w, p, 1), center(w, p, 2)];
    let ry = [radius_y(p, 0), radius_y(p, 1), radius_y(p, 2)];
    let rx = [0, 1, 2].map(|i| radius_x(w, p, i).max(0.01));
    let m = smooth(0.0, 0.22, p);
    let link = 760.0 * (1.0 - smooth(0.20, 0.43, p));
    let mut raw = [0.0_f32; N];
    for (j, v) in raw.iter_mut().enumerate() {
        let x = j as f32 * step - PAD;
        let chain = chain_field(x, cs, ry, rx, p);
        let mut h = smax(search_field(x, &bar, p), chain, link);
        // Smooth upper saturation, identical to V14. No hard Y intersection.
        let panel = search_field(x, &bar, p);
        if h > 675.0 && h > panel {
            let q = ((h - 675.0) / 54.0).clamp(0.0, 1.0);
            h = (675.0 + 54.0 * (q + q * q - q * q * q)).max(panel);
        }
        *v = ((1.0 - m) * full.field(x) + m * h).min(729.0);
    }
    // V14 sigma: 0.7 logical px at maximum (2.8 supersampled pixels).
    let sigma = 0.9 * (std::f32::consts::PI * p).sin().powi(2) / step;
    let mut out = [[0.0; 4]; PROFILE_VECS];
    if sigma > 0.1 {
        let n = (4.0 * sigma + 0.5).floor() as isize;
        let weights: Vec<f32> = (-n..=n)
            .map(|k| (-0.5 * (k as f32 / sigma).powi(2)).exp())
            .collect();
        let sum: f32 = weights.iter().sum();
        for j in 0..N {
            let h: f32 = weights
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let k = (j as isize + i as isize - n).clamp(0, N as isize - 1) as usize;
                    raw[k] * a
                })
                .sum();
            out[j / 4][j % 4] = (h / sum).min(729.0);
        }
    } else {
        for j in 0..N {
            out[j / 4][j % 4] = raw[j];
        }
    }
    out
}
fn sample(profile: &PackedProfile, w: f32, x: f32) -> f32 {
    let q = ((x + PAD) / (w + 2.0 * PAD) * (N - 1) as f32).clamp(0.0, (N - 1) as f32);
    let i = q.floor() as usize;
    let j = (i + 1).min(N - 1);
    let t = q - i as f32;
    profile[i / 4][i % 4] * (1.0 - t) + profile[j / 4][j % 4] * t
}
// Conservative per-column region. Check both pixel edges and every intervening
// profile knot; linear interpolation cannot hide a smaller interior value.
// Merge adjacent columns with identical y/height into one protocol rectangle.
pub fn region(
    curve: &Curve,
    w: f32,
    p: f32,
    dest: (i32, i32),
    scale: (f32, f32),
    center_xy: [f32; 2],
) -> Vec<[i32; 4]> {
    let (dw, dh) = dest;
    let (sx, sy) = scale;
    let [cx, cy] = center_xy;
    if dw <= 0 || dh <= 0 || w <= 0.0 || sx <= 0.0 || sy <= 0.0 {
        return Vec::new();
    }
    let prof = profile(curve, w, p);
    let step = (w + 2.0 * PAD) / (N - 1) as f32;
    let mut out: Vec<[i32; 4]> = Vec::new();
    let left = (cx - (w * 0.5 + PAD) * sx).floor().max(0.0) as i32;
    let right = (cx + (w * 0.5 + PAD) * sx).ceil().min(dw as f32) as i32;
    for x in left..right {
        let a = (x as f32 - cx) / sx + w * 0.5;
        let b = a + 1.0 / sx;
        let mut h = sample(&prof, w, a).min(sample(&prof, w, b));
        let first = ((a + PAD) / step).ceil().max(0.0) as usize;
        let last = (((b + PAD) / step).floor().max(0.0) as usize).min(N - 1);
        for j in first..=last {
            h = h.min(prof[j / 4][j % 4]);
        }
        if h <= 0.0 {
            continue;
        }
        let y0 = (cy - h.sqrt() * sy).ceil().max(0.0) as i32;
        let y1 = (cy + h.sqrt() * sy).floor().min(dh as f32) as i32;
        if y1 <= y0 {
            continue;
        }
        if let Some(q) = out.last_mut()
            && q[0] + q[2] == x
            && q[1] == y0
            && q[3] == y1 - y0
        {
            q[2] += 1;
            continue;
        }
        out.push([x, y0, 1, y1 - y0]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_chain_retains_necks_before_release() {
        let w = 580.0;
        for p in [0.40, 0.48, 0.52] {
            let f = profile(&Curve::for_height(1.0, 27.0, HEIGHT), w, p);
            for i in 0..2 {
                let x = (center(w, p, i) + center(w, p, i + 1)) * 0.5;
                assert!(sample(&f, w, x) > 100.0, "neck {i} at {p}");
            }
        }
        let f = profile(&Curve::for_height(1.0, 27.0, HEIGHT), w, 1.0);
        for x in [460.0, 522.0] {
            assert!(sample(&f, w, x) < 0.0);
        }
    }
    #[test]
    fn search_cap_pulls_toward_chain_and_recovers() {
        let curve = Curve::for_height(1.0, 27.0, HEIGHT);
        let w = 394.0;
        let bar = curve.horizontal_section(w, HEIGHT);
        for x in [-2.0, 0.0, 20.0, 100.0, w - 27.0, w, w + 4.0] {
            assert_eq!(search_field(x, &bar, 0.0), bar.field(x));
            assert_eq!(search_field(x, &bar, 1.0), bar.field(x));
        }
        let p = 0.45;
        assert_eq!(search_field(100.0, &bar, p), 729.0);
        assert!(search_field(w + 2.0, &bar, p) > 0.0);
        assert!(search_field(w + 5.0, &bar, p) < 0.0);
        for j in 0..=200 {
            let x = w - 50.0 + j as f32 * 0.3;
            assert!(search_field(x, &bar, p) <= 729.001);
        }
        // The opposite cap remains exactly the shared contour.
        for x in [0.0, 5.0, 10.0, 20.0, 30.0] {
            assert_eq!(search_field(x, &bar, p), bar.field(x));
        }
    }
    #[test]
    fn bezier_chain_has_shallow_valleys() {
        let w = 580.0;
        let p = 0.45;
        let cs = [0, 1, 2].map(|i| center(w, p, i));
        let ry = [0, 1, 2].map(|i| radius_y(p, i));
        let rx = [0, 1, 2].map(|i| radius_x(w, p, i));
        for i in 0..2 {
            let x = cs[i] + (cs[i + 1] - cs[i]) * 0.47;
            let expected = ry[i].min(ry[i + 1]) * 0.86;
            assert!((chain_field(x, cs, ry, rx, p).sqrt() - expected).abs() < 0.01);
        }
    }
    #[test]
    fn fixed_width_only_shortens_search() {
        let w = crate::config::LAUNCHER_WIDTH as f32;
        assert_eq!(main_width(w, 0.0), 540.0);
        assert_eq!(main_width(w, 1.0), 354.0);
        for j in 0..=100 {
            let p = j as f32 / 100.0;
            assert!((main_width(580.0, p) - main_width(w, p) - 40.0).abs() < 0.001);
            for i in 0..3 {
                assert!((center(580.0, p, i) - center(w, p, i) - 40.0).abs() < 0.001);
                assert_eq!(radius_x(w, p, i), radius_x(580.0, p, i));
            }
        }
        let curve = Curve::for_height(1.0, 27.0, HEIGHT);
        let f = profile(&curve, w, 1.0);
        for x in [358.0, 420.0, 482.0] {
            assert!(sample(&f, w, x) < 0.0);
        }
        for i in 0..3 {
            assert_eq!(hit(w, 1.0, 389.0 + 62.0 * i as f32, 27.0), Some(i));
        }
    }
    #[test]
    fn endpoints_and_height() {
        let w = 580.0;
        assert_eq!(main_width(w, 0.0), 580.0);
        assert_eq!(main_width(w, 1.0), 394.0);
        for i in 0..3 {
            assert_eq!(center(w, 1.0, i), 429.0 + 62.0 * i as f32);
            assert_eq!(radius_y(1.0, i), 27.0);
            assert_eq!(radius_x(w, 1.0, i), 26.5);
            assert_eq!(icon_alpha(0.5, i), 0.0);
            assert_eq!(icon_alpha(1.0, i), 1.0);
            assert_eq!(icon_blur(1.0, i), 0.0);
            assert_eq!(hit(w, 1.0, center(w, 1.0, i), 27.0), Some(i));
        }
        assert_eq!(radius_y(0.0, 1), 20.0);
        assert_eq!(radius_y(0.0, 2), 17.0);
        for i in 0..=132 {
            let p = i as f32 / 132.0;
            let f = profile(&Curve::for_height(1.0, 27.0, HEIGHT), w, p);
            assert!(f.iter().flatten().all(|v| v.is_finite() && *v <= 729.0));
            assert!((sample(&f, w, 100.0) - 729.0).abs() < 0.001);
        }
        let f = profile(&Curve::for_height(1.0, 27.0, HEIGHT), w, 1.0);
        for x in [398.0, 460.0, 522.0] {
            assert!(sample(&f, w, x) < 0.0);
        }
    }
    #[test]
    fn mask_excludes_detached_gaps_at_fractional_scale() {
        let c = Curve::for_height(1.0, 27.0, HEIGHT);
        for s in [1.0_f32, 1.2, 1.5, 2.0] {
            let d = ((580.0 * s).ceil() as i32, (54.0 * s).ceil() as i32);
            let cx = d.0 as f32 * 0.5;
            let cy = d.1 as f32 * 0.5;
            let rects = region(&c, 580.0, 1.0, d, (s, s), [cx, cy]);
            let has = |x: i32, y: i32| {
                rects
                    .iter()
                    .any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            };
            let x = |v: f32| (cx + (v - 290.0) * s).floor() as i32;
            assert!(has(x(553.0), cy as i32));
            assert!(!has(x(522.0), cy as i32));
        }
    }
}

#[cfg(test)]
mod smooth_symbol_tests {
    use super::*;
    #[test]
    fn blur_tracks_do_not_quantize() {
        let a = icon_blur(0.75, 0);
        let b = icon_blur(0.751, 0);
        assert!(a > b && a - b < 0.1);
        assert_eq!(merge_icon_blur(0.0), 0.0);
        assert_eq!(merge_icon_blur(1.0), BLUR_LEVELS as f32);
        assert!(merge_icon_blur(0.151) > merge_icon_blur(0.150));
    }
}
