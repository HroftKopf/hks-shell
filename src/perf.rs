//! Opt-in CPU wall-clock profiling. No per-frame terminal I/O.
pub(crate) mod presentation;

use std::{
    cell::RefCell,
    sync::OnceLock,
    time::{Duration, Instant},
};
const LIMIT: usize = 2048;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Configure,
    Resize,
    Refresh,
    Blur,
    Acquire,
    Uniforms,
    Glyphs,
    Encode,
    Submit,
    Present,
    Frame,
    Swapchain,
    Visual,
    PresentInterval,
    CallbackInterval,
    PresentGap,
    CallbackGap,
    SlowDispatch,
    SlowIpc,
    SlowConfig,
    SlowUsage,
    SlowClipboard,
    FirstPresent,
    Layout,
    Prepare,
}
const STAGES: [Stage; 25] = [
    Stage::Configure,
    Stage::Resize,
    Stage::Refresh,
    Stage::Blur,
    Stage::Acquire,
    Stage::Uniforms,
    Stage::Glyphs,
    Stage::Encode,
    Stage::Submit,
    Stage::Present,
    Stage::Frame,
    Stage::Swapchain,
    Stage::Visual,
    Stage::PresentInterval,
    Stage::CallbackInterval,
    Stage::PresentGap,
    Stage::CallbackGap,
    Stage::SlowDispatch,
    Stage::SlowIpc,
    Stage::SlowConfig,
    Stage::SlowUsage,
    Stage::SlowClipboard,
    Stage::FirstPresent,
    Stage::Layout,
    Stage::Prepare,
];
struct Samples {
    values: [Vec<f64>; STAGES.len()],
    phase_start: u64,
    phases: Vec<&'static str>,
    feedback: Vec<[i128; 3]>,
    surface_events: std::collections::BTreeMap<&'static str, usize>,
    last: Instant,
}
thread_local! {
    static SAMPLES: RefCell<Samples> = RefCell::new(Samples {
        values: std::array::from_fn(|_| Vec::new()),
        phase_start: 0,
        phases: Vec::new(),
        feedback: Vec::new(),
        surface_events: Default::default(),
        last: Instant::now(),
    });
}

/// Batch rare surface events with the timing report, away from presentation.
pub fn surface_event(reason: &'static str) {
    if scripted() {
        SAMPLES.with(|s| *s.borrow_mut().surface_events.entry(reason).or_default() += 1);
    }
}

/// Only the isolated process started by scripts/profile_launcher.py opts in.
pub fn scripted() -> bool {
    static SCRIPTED: OnceLock<bool> = OnceLock::new();
    *SCRIPTED.get_or_init(|| std::env::var("HKS_PROFILE_SESSION").as_deref() == Ok("1"))
}

pub fn opening_started() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// Start at show(), stop on the first successful queue.present(). Failed
/// acquisitions leave the timer armed. No sample if the surface goes away.
pub fn presented(start: &mut Option<Instant>, now: Instant) {
    if let Some(start) = start.take() {
        record(
            Stage::FirstPresent,
            now.saturating_duration_since(start),
            now,
        );
    }
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("HKS_PROFILE").is_some())
}
pub struct Span {
    stage: Stage,
    start: Option<Instant>,
    min_ms: f64,
}
pub fn span(stage: Stage) -> Span {
    Span {
        stage,
        start: enabled().then(Instant::now),
        min_ms: 0.0,
    }
}
/// Record only operations that consume a significant part of a frame budget.
/// Fast periodic housekeeping must not delay idle reports.
pub fn slow_span(stage: Stage) -> Span {
    Span {
        stage,
        start: enabled().then(Instant::now),
        min_ms: 2.0,
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            if elapsed < self.min_ms {
                return;
            }
            SAMPLES.with(|s| {
                let mut s = s.borrow_mut();
                let v = &mut s.values[self.stage as usize];
                if v.len() < LIMIT {
                    v.push(elapsed);
                }
                s.last = Instant::now();
            });
        }
    }
}
pub fn report_if_idle() {
    gpu_report_if_due();
    if !enabled() {
        return;
    }
    SAMPLES.with(|s| {
        let mut s = s.borrow_mut();
        if s.last.elapsed() < Duration::from_millis(250) {
            return;
        }
        report_samples(&mut s);
    });
}
pub fn report() {
    if enabled() {
        SAMPLES.with(|s| report_samples(&mut s.borrow_mut()));
    }
    GPU_SAMPLES.with(|s| gpu_report(&mut s.borrow_mut()));
}
fn report_samples(s: &mut Samples) {
    if !s.phases.is_empty() {
        eprintln!("[profile] phases {} {:?}", s.phase_start, s.phases);
        s.phases.clear();
    }
    if !s.feedback.is_empty() {
        eprintln!("[profile] feedback {:?}", s.feedback);
        s.feedback.clear();
    }
    for (reason, count) in std::mem::take(&mut s.surface_events) {
        eprintln!("[profile] surface {reason}={count}");
    }
    if s.values.iter().all(Vec::is_empty) {
        return;
    }
    eprintln!("[perf] CPU wall time in ms; nested spans are not additive");
    for (stage, v) in STAGES.into_iter().zip(&mut s.values) {
        if v.is_empty() {
            continue;
        }
        // Preserve the actual distribution across openings, rather than
        // averaging per-opening percentiles. Flush only in an idle report.
        if scripted() {
            eprintln!("[profile] samples {stage:?} {v:?}");
        }
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let avg = v.iter().sum::<f64>() / n as f64;
        let p95 = v[((n - 1) * 95).div_ceil(100)];
        eprintln!(
            "[perf] {stage:?} n={n} avg={avg:.3} p95={p95:.3} max={:.3}",
            v[n - 1]
        );
        v.clear();
    }
}

struct GpuSamples {
    values: [Vec<f64>; 4],
    last: Instant,
}
thread_local! {static GPU_SAMPLES:RefCell<GpuSamples>=RefCell::new(GpuSamples{values:std::array::from_fn(|_|Vec::new()),last:Instant::now()});}
pub fn gpu_sample(stage: usize, ms: f64) {
    GPU_SAMPLES.with(|s| {
        let mut s = s.borrow_mut();
        let v = &mut s.values[stage];
        if v.len() < LIMIT {
            v.push(ms);
        }
    });
}
fn gpu_report_if_due() {
    GPU_SAMPLES.with(|s| {
        let mut s = s.borrow_mut();
        if s.last.elapsed() >= Duration::from_secs(2) {
            gpu_report(&mut s);
        }
    });
}
fn gpu_report(s: &mut GpuSamples) {
    s.last = Instant::now();
    for (name, v) in ["Scene", "Transition", "DirectTotal", "EffectTotal"]
        .into_iter()
        .zip(&mut s.values)
    {
        if v.is_empty() {
            continue;
        }
        if scripted() {
            eprintln!("[profile] samples Gpu{name} {v:?}");
        }
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let avg = v.iter().sum::<f64>() / n as f64;
        eprintln!(
            "[gpu] {name} n={n} avg={avg:.3} p95={:.3} max={:.3} ms",
            v[((n - 1) * 95).div_ceil(100)],
            v[n - 1]
        );
        v.clear();
    }
}

/// Keep long gaps separate: they may represent idle time between animation
/// bursts or a real stall, so neither discard them nor mix into pacing stats.
fn interval_stage(stage: Stage, dt: Duration) -> Stage {
    if dt <= Duration::from_millis(100) {
        return stage;
    }
    match stage {
        Stage::PresentInterval => Stage::PresentGap,
        Stage::CallbackInterval => Stage::CallbackGap,
        _ => stage,
    }
}

/// Client-side interval, not actual display presentation feedback.
pub fn frame_interval(stage: Stage, last: &mut Option<Instant>, now: Instant, animating: bool) {
    if !enabled() || !animating {
        *last = None;
        return;
    }
    if let Some(previous) = last.replace(now) {
        let dt = now.saturating_duration_since(previous);
        let stage = interval_stage(stage, dt);
        record(stage, dt, now);
    }
}

fn record(stage: Stage, dt: Duration, now: Instant) {
    SAMPLES.with(|s| {
        let mut s = s.borrow_mut();
        let v = &mut s.values[stage as usize];
        if v.len() < LIMIT {
            v.push(dt.as_secs_f64() * 1000.0);
        }
        s.last = now;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_present_is_recorded_once_per_opening() {
        let start = Instant::now();
        let mut timer = Some(start);
        presented(&mut timer, start + Duration::from_millis(8));
        presented(&mut timer, start + Duration::from_millis(14));
        assert!(timer.is_none());
        SAMPLES.with(|s| {
            let mut s = s.borrow_mut();
            let samples = &mut s.values[Stage::FirstPresent as usize];
            assert_eq!(samples.as_slice(), &[8.0]);
            samples.clear();
        });
    }

    #[test]
    fn long_intervals_are_retained_separately() {
        for (normal, gap) in [
            (Stage::PresentInterval, Stage::PresentGap),
            (Stage::CallbackInterval, Stage::CallbackGap),
        ] {
            assert_eq!(interval_stage(normal, Duration::from_millis(100)), normal);
            assert_eq!(interval_stage(normal, Duration::from_millis(101)), gap);
            assert_eq!(interval_stage(normal, Duration::from_millis(5)), normal);
        }
    }
    #[test]
    fn stage_indices_match_sample_slots() {
        for (i, stage) in STAGES.into_iter().enumerate() {
            assert_eq!(stage as usize, i);
        }
    }
}
