//! Optional wp_presentation feedback for the isolated launcher profiler.
//! Match by submission number, since feedback can arrive after surface teardown.
use super::{LIMIT, SAMPLES};
use crate::app::App;
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, globals::GlobalList,
    protocol::wl_surface::WlSurface,
};
use wayland_protocols::wp::presentation_time::client::{
    wp_presentation::WpPresentation,
    wp_presentation_feedback::{Event, WpPresentationFeedback},
};

#[derive(Default)]
pub(crate) struct Trace {
    manager: Option<WpPresentation>,
    submitted: u64,
}

impl Trace {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Self> {
        if !super::scripted() {
            return None;
        }
        let mut trace = Self::default();
        let status = if std::env::var("HKS_PRESENTATION_FEEDBACK").as_deref() == Ok("0") {
            "disabled"
        } else {
            trace.manager = globals.bind(qh, 1..=2, ()).ok();
            if trace.manager.is_some() {
                "enabled"
            } else {
                "unavailable"
            }
        };
        eprintln!("[profile] presentation={status}");
        Some(trace)
    }

    /// The feedback request targets the next wl_surface commit. Install it
    /// only after acquisition succeeded, immediately before queue.present().
    pub fn request(&mut self, surface: &WlSurface, qh: &QueueHandle<App>, phase: &'static str) {
        SAMPLES.with(|samples| {
            let mut s = samples.borrow_mut();
            if s.phases.is_empty() {
                s.phase_start = self.submitted;
            }
            if s.phases.len() < LIMIT {
                s.phases.push(phase);
            }
        });
        if let Some(manager) = &self.manager {
            manager.feedback(surface, qh, self.submitted);
        }
        self.submitted += 1;
    }
}

// Only subtract timestamps from the same presentation clock.
delegate_noop!(App: ignore WpPresentation);

impl Dispatch<WpPresentationFeedback, u64> for App {
    fn event(
        _: &mut Self,
        _: &WpPresentationFeedback,
        event: Event,
        frame: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (timestamp, refresh) = match event {
            Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                ..
            } => {
                let seconds = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                (
                    i128::from(seconds) * 1_000_000_000 + i128::from(tv_nsec),
                    refresh,
                )
            }
            Event::Discarded => (-1, 0),
            _ => return, // sync_output is not a terminal event.
        };
        SAMPLES.with(|samples| {
            let mut s = samples.borrow_mut();
            if s.feedback.len() < LIMIT {
                s.feedback
                    .push([i128::from(*frame), timestamp, i128::from(refresh)]);
            }
        });
    }
}
