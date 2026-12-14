//! Deterministic sampling in normalized time, independent of frame rate.
pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub fn keyframe(p: f32, kfs: &[(f32, f32)]) -> f32 {
    let p = p.clamp(0.0, 1.0);
    for w in kfs.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if p <= t1 {
            let local = if t1 > t0 { (p - t0) / (t1 - t0) } else { 1.0 };
            return v0 + (v1 - v0) * smoothstep(0.0, 1.0, local);
        }
    }
    kfs.last().map_or(1.0, |&(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints_and_midpoint() {
        let k = [(0.0, 0.0), (1.0, 1.0)];
        assert_eq!(keyframe(-1.0, &k), 0.0);
        assert_eq!(keyframe(0.5, &k), 0.5);
        assert_eq!(keyframe(2.0, &k), 1.0);
    }
}

// A retargetable scalar track. Sampling uses elapsed time rather than frame count.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    from: f32,
    to: f32,
    start: std::time::Instant,
    duration: std::time::Duration,
}
impl Track {
    pub fn new(
        from: f32,
        to: f32,
        start: std::time::Instant,
        duration: std::time::Duration,
    ) -> Self {
        Self {
            from,
            to,
            start,
            duration,
        }
    }
    pub fn sample(self, now: std::time::Instant) -> (f32, bool) {
        let p = if self.duration.is_zero() {
            1.0
        } else {
            (now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32())
                .clamp(0.0, 1.0)
        };
        (
            self.from + (self.to - self.from) * smoothstep(0.0, 1.0, p),
            p >= 1.0,
        )
    }
    #[allow(dead_code)]
    pub fn retarget(&mut self, to: f32, now: std::time::Instant, duration: std::time::Duration) {
        *self = Self::new(self.sample(now).0, to, now, duration);
    }
}
#[cfg(test)]
mod track_tests {
    use super::*;
    #[test]
    fn retarget_is_continuous() {
        let start = std::time::Instant::now();
        let duration = std::time::Duration::from_millis(200);
        let mut t = Track::new(0.0, 1.0, start, duration);
        let mid = start + duration / 2;
        assert_eq!(t.sample(mid), (0.5, false));
        t.retarget(0.0, mid, duration);
        assert_eq!(t.sample(mid), (0.5, false));
        assert_eq!(t.sample(mid + duration), (0.0, true));
    }
}

pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let bez = |a: f32, b: f32, u: f32| {
        let mu = 1.0 - u;
        3.0 * mu * mu * u * a + 3.0 * mu * u * u * b + u * u * u
    };
    let (mut lo, mut hi, mut u) = (0.0_f32, 1.0_f32, t);
    for _ in 0..20 {
        u = 0.5 * (lo + hi);
        if bez(x1, x2, u) < t {
            lo = u;
        } else {
            hi = u;
        }
    }
    bez(y1, y2, u)
}

// Shared normalized progress helper for launcher tracks.
pub fn progress(elapsed: f32, duration: f32) -> f32 {
    (elapsed / duration).clamp(0.0, 1.0)
}
#[cfg(test)]
mod easing_tests {
    use super::*;
    #[test]
    fn original_bezier_endpoints() {
        assert!(cubic_bezier(0.22, 0.61, 0.36, 1.0, 0.0).abs() < 0.00001);
        assert!((cubic_bezier(0.22, 0.61, 0.36, 1.0, 1.0) - 1.0).abs() < 0.00001);
    }
}

/// Exponential interpolation with a reference refresh rate. Splitting a time
/// interval into more frames does not change the remaining distance.
pub fn decay_step(reference_step: f32, reference_hz: f32, dt: f32) -> f32 {
    if !dt.is_finite() || dt <= 0.0 {
        return 0.0;
    }
    1.0 - (1.0 - reference_step.clamp(0.0, 1.0)).powf(reference_hz.max(0.0) * dt)
}
#[cfg(test)]
mod decay_tests {
    use super::*;
    #[test]
    fn matches_reference_at_180hz() {
        assert!((decay_step(0.22, 180.0, 1.0 / 180.0) - 0.22).abs() < 0.00001);
    }
    #[test]
    fn independent_of_frame_partition() {
        for hz in [60.0, 120.0, 180.0, 240.0] {
            let remaining = (1.0 - decay_step(0.22, 180.0, 1.0 / hz)).powf(hz / 10.0);
            let expected = 1.0 - decay_step(0.22, 180.0, 0.1);
            assert!((remaining - expected).abs() < 0.00001);
        }
    }
}

/// Shared, single-overshoot expansion. Ease into the peak, then give the
/// final settle 42% of the duration with zero velocity at both ends.
pub const LIST_EXPAND_SECONDS: f32 = 0.260;
pub const LIST_PEAK: f32 = 0.58;
pub fn list_reveal(p: f32) -> f32 {
    let x = p.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}
pub fn list_height(from: f32, to: f32, extra: f32, p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if p <= 0.0 {
        return from;
    }
    if p >= 1.0 {
        return to;
    }
    let peak = to + extra.max(0.0);
    if p <= LIST_PEAK {
        let t = p / LIST_PEAK;
        from + (peak - from) * cubic_bezier(0.25, 0.30, 0.42, 1.0, t)
    } else {
        peak - extra.max(0.0) * list_reveal((p - LIST_PEAK) / (1.0 - LIST_PEAK))
    }
}
#[cfg(test)]
mod list_motion_tests {
    use super::*;
    #[test]
    fn exact_endpoints_and_soft_tail() {
        assert_eq!(list_height(54.0, 500.0, 8.0, 0.0), 54.0);
        assert_eq!(list_height(54.0, 500.0, 8.0, 1.0), 500.0);
        assert!((list_height(54.0, 500.0, 8.0, LIST_PEAK) - 508.0).abs() < 0.001);
        assert!((list_height(54.0, 500.0, 8.0, 0.99) - 500.0).abs() < 0.01);
        assert_eq!(list_reveal(0.0), 0.0);
        assert_eq!(list_reveal(1.0), 1.0);
    }
}

/// Accumulate wheel events into a target, then approach it with a
/// refresh-rate independent, non-overshooting exponential decay.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothScroll {
    target: Option<f32>,
    last: Option<std::time::Instant>,
}
impl SmoothScroll {
    pub fn active(&self) -> bool {
        self.target.is_some()
    }
    pub fn cancel(&mut self) {
        *self = Self::default();
    }
    pub fn wheel(&mut self, current: f32, delta: f32, limit: f32, now: std::time::Instant) -> bool {
        if !delta.is_finite() || delta == 0.0 {
            return false;
        }
        let base = self.target.unwrap_or(current).clamp(0.0, limit);
        let target = (base + delta * 3.0).clamp(0.0, limit);
        if target == base {
            return false;
        }
        self.target = Some(target);
        if self.last.is_none() {
            self.last = Some(now);
        }
        true
    }
    pub fn tick(&mut self, current: &mut f32, limit: f32, now: std::time::Instant) -> bool {
        let old = *current;
        *current = current.clamp(0.0, limit);
        if let Some(target) = self.target {
            let target = target.clamp(0.0, limit);
            self.target = Some(target);
            let dt = self
                .last
                .replace(now)
                .map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
            // 95% of the remaining movement in about 105ms. New events
            // accumulate without restarting an ease-in delay.
            *current = target + (*current - target) * (-dt / 0.035).exp();
            if (*current - target).abs() <= 0.15 {
                *current = target;
                self.cancel();
            }
        }
        old != *current
    }
}
#[cfg(test)]
mod smooth_scroll_tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn triple_distance_accumulation_and_no_overshoot() {
        let now = Instant::now();
        let mut m = SmoothScroll::default();
        let mut x = 0.0;
        assert!(m.wheel(x, 10.0, 1000.0, now));
        assert!(m.tick(&mut x, 1000.0, now + Duration::from_millis(16)));
        assert!(x > 0.0 && x < 30.0);
        assert!(m.wheel(x, 10.0, 1000.0, now + Duration::from_millis(16)));
        m.tick(&mut x, 1000.0, now + Duration::from_secs(1));
        assert_eq!(x, 60.0);
        assert!(!m.active());
    }
    #[test]
    fn reversing_and_shrinking_bounds() {
        let now = Instant::now();
        let mut m = SmoothScroll::default();
        let mut x = 50.0;
        m.wheel(x, 100.0, 150.0, now);
        m.tick(&mut x, 150.0, now + Duration::from_millis(20));
        m.wheel(x, -100.0, 150.0, now + Duration::from_millis(20));
        let before = x;
        m.tick(&mut x, 80.0, now + Duration::from_millis(40));
        assert!(x < before && x >= 0.0 && x <= 80.0);
        m.tick(&mut x, 80.0, now + Duration::from_secs(1));
        assert_eq!(x, 0.0);
    }
    #[test]
    fn equal_elapsed_time_at_different_frame_rates() {
        let now = Instant::now();
        let mut a = SmoothScroll::default();
        let mut b = SmoothScroll::default();
        let mut x = 0.0;
        let mut y = 0.0;
        a.wheel(x, 100.0, 1000.0, now);
        b.wheel(y, 100.0, 1000.0, now);
        for n in 1..=12 {
            a.tick(&mut x, 1000.0, now + Duration::from_millis(n * 5));
        }
        b.tick(&mut y, 1000.0, now + Duration::from_millis(60));
        assert!((x - y).abs() < 0.001);
    }
}

/// Shared switch motion: exact endpoints, reversible from the displayed value.
#[derive(Clone, Copy, Debug)]
pub struct ToggleMotion {
    pub value: f32,
    target: bool,
    track: Option<Track>,
}
impl ToggleMotion {
    pub fn new(on: bool) -> Self {
        Self {
            value: if on { 1.0 } else { 0.0 },
            target: on,
            track: None,
        }
    }
    pub fn active(&self) -> bool {
        self.track.is_some()
    }
    pub fn update(&mut self, on: bool, now: std::time::Instant) -> bool {
        let mut changed = false;
        if let Some(track) = self.track {
            let (value, done) = track.sample(now);
            changed |= value != self.value;
            self.value = value;
            if done {
                self.track = None;
            }
        }
        if on != self.target {
            self.target = on;
            let to = if on { 1.0 } else { 0.0 };
            self.track = Some(Track::new(
                self.value,
                to,
                now,
                std::time::Duration::from_secs_f32(0.14 * (to - self.value).abs().max(0.2)),
            ));
            changed = true;
        }
        changed
    }
}
#[cfg(test)]
mod toggle_motion_tests {
    use super::*;
    #[test]
    fn reversible_and_exact() {
        let now = std::time::Instant::now();
        let mut t = ToggleMotion::new(false);
        assert!(t.update(true, now));
        assert_eq!(t.value, 0.0);
        let mid = now + std::time::Duration::from_millis(70);
        t.update(true, mid);
        assert!((t.value - 0.5).abs() < 0.001);
        let before = t.value;
        t.update(false, mid);
        assert_eq!(t.value, before);
        t.update(false, mid + std::time::Duration::from_millis(140));
        assert_eq!(t.value, 0.0);
        assert!(!t.active());
    }
}

/// Shared settings dropdown motion. Opening retains the soft settling tail;
/// closing starts at the actual visible height and only moves toward zero.
#[derive(Clone, Copy, Debug, Default)]
pub struct DropdownMotion {
    pub open: bool,
    pub phase: f32,
    pub gap: f32,
    motion: Option<(std::time::Instant, f32, f32, f32)>,
}
impl DropdownMotion {
    pub fn active(&self) -> bool {
        self.motion.is_some()
    }
    pub fn set_open(&mut self, open: bool, height: f32, now: std::time::Instant) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.motion = Some((now, self.phase, self.gap, height));
    }
    pub fn tick(&mut self, now: std::time::Instant) -> bool {
        let Some((start, phase, gap, height)) = self.motion else {
            return false;
        };
        let fraction = if self.open {
            (1.0 - phase).max(0.05)
        } else {
            (gap / height.max(1.0)).clamp(0.05, 1.0)
        };
        let seconds = if self.open {
            LIST_EXPAND_SECONDS
        } else {
            0.110
        };
        let p = progress(
            now.saturating_duration_since(start).as_secs_f32(),
            seconds * fraction,
        );
        if self.open {
            self.phase = phase + (1.0 - phase) * p;
            self.gap = list_height(gap, height, 4.0, p);
        } else {
            let remain = 1.0 - smoothstep(0.0, 1.0, p);
            self.phase = phase * remain;
            self.gap = gap * remain;
        }
        if p >= 1.0 {
            self.phase = if self.open { 1.0 } else { 0.0 };
            self.gap = if self.open { height } else { 0.0 };
            self.motion = None;
        }
        true
    }
    pub fn opacity(&self) -> f32 {
        // Text reaches full clarity at ~74% of opening, instead of at the end.
        list_reveal((self.phase * 1.35).min(1.0))
    }
}
#[cfg(test)]
mod dropdown_motion_tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn close_never_grows_even_when_retargeted_during_opening() {
        let start = Instant::now();
        for ms in [50, 151, 260, 300] {
            let mut d = DropdownMotion::default();
            d.set_open(true, 106.0, start);
            let close = start + Duration::from_millis(ms);
            d.tick(close);
            let gap = d.gap;
            d.set_open(false, 106.0, close);
            d.tick(close);
            assert_eq!(d.gap, gap);
            let mut previous = d.gap;
            for step in 1..=12 {
                d.tick(close + Duration::from_millis(step * 10));
                assert!(d.gap <= previous + 0.0001);
                previous = d.gap;
            }
            assert_eq!(d.gap, 0.0);
            assert!(!d.active());
        }
    }
    #[test]
    fn text_reveals_earlier() {
        let d = DropdownMotion {
            phase: 0.6,
            ..Default::default()
        };
        assert!(d.opacity() > list_reveal(d.phase));
        let d = DropdownMotion {
            phase: 0.75,
            ..Default::default()
        };
        assert_eq!(d.opacity(), 1.0);
    }
}
