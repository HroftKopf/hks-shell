//! Frame scheduling policy, independent of the window role or GPU backend.
use std::time::{Duration, Instant};
/// A hidden daemon only needs to drain background work. Wayland and IPC
/// remain in poll's descriptor set, so either can wake it immediately.
pub fn tick_period(visible: bool) -> Duration {
    if visible {
        Duration::from_millis(40)
    } else {
        Duration::from_secs(1)
    }
}

pub fn poll_budget(visible: bool, animating: bool, elapsed: Duration) -> Duration {
    let remaining = tick_period(visible).saturating_sub(elapsed);
    // Closing during a scroll can leave an unfinished animation with no surface.
    if visible && animating {
        remaining.min(Duration::from_millis(2))
    } else {
        remaining
    }
}

const WATCHDOG: Duration = Duration::from_millis(100);
#[derive(Default, Debug)]
pub struct FrameGate {
    committed_at: Option<Instant>,
}
impl FrameGate {
    pub fn waiting(&self, now: Instant) -> bool {
        self.committed_at
            .is_some_and(|t| now.saturating_duration_since(t) < WATCHDOG)
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.committed_at
            .map(|t| WATCHDOG.saturating_sub(now.saturating_duration_since(t)))
            .filter(|d| !d.is_zero())
    }
    pub fn submitted(&mut self, now: Instant) {
        self.committed_at.get_or_insert(now);
    }
    pub fn release(&mut self) {
        self.committed_at = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_launcher_ignores_unfinished_animations() {
        for animating in [false, true] {
            assert_eq!(
                poll_budget(false, animating, Duration::ZERO),
                Duration::from_secs(1)
            );
            assert_eq!(
                poll_budget(false, animating, Duration::from_millis(760)),
                Duration::from_millis(240)
            );
        }
    }

    #[test]
    fn visible_deadlines_keep_animation_and_caret_pacing() {
        assert_eq!(
            poll_budget(true, true, Duration::ZERO),
            Duration::from_millis(2)
        );
        assert_eq!(
            poll_budget(true, false, Duration::ZERO),
            Duration::from_millis(40)
        );
        assert_eq!(
            poll_budget(true, true, Duration::from_millis(39)),
            Duration::from_millis(1)
        );
        assert_eq!(
            poll_budget(true, false, Duration::from_secs(1)),
            Duration::ZERO
        );
    }

    #[test]
    fn failed_acquire_never_blocks_retry() {
        let mut g = FrameGate::default();
        let now = Instant::now();
        assert!(!g.waiting(now));
        g.submitted(now);
        g.release();
        assert!(!g.waiting(now));
    }
    #[test]
    fn fallback_does_not_restart_expired_watchdog() {
        let mut g = FrameGate::default();
        let now = Instant::now();
        g.submitted(now);
        g.submitted(now + WATCHDOG);
        assert!(!g.waiting(now + WATCHDOG));
        assert_eq!(g.remaining(now + WATCHDOG), None);
        g.release();
        g.submitted(now + WATCHDOG);
        assert!(g.waiting(now + WATCHDOG));
    }
    #[test]
    fn callback_or_watchdog_releases_gate() {
        let mut g = FrameGate::default();
        let now = Instant::now();
        g.submitted(now);
        assert!(g.waiting(now));
        assert_eq!(g.remaining(now), Some(WATCHDOG));
        assert!(!g.waiting(now + WATCHDOG));
        g.release();
        assert_eq!(g.remaining(now), None);
    }
}
