//! Frame scheduling policy, independent of the window role or GPU backend.
use std::time::{Duration, Instant};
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
