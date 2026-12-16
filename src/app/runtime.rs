//! Runtime state owned by the daemon. Reopening resets motion and feedback,
//! while protocol handles, configured keyboard repeat and caches survive.
use super::ConfigStamp;
use super::SURFACE_HEIGHT;
use crate::renderer::{BAR_H, GlassParams};
use crate::search::Mode;
use smithay_client_toolkit::output::OutputState;
use smithay_client_toolkit::registry::RegistryState;
use smithay_client_toolkit::seat::{SeatState, keyboard::Keysym};
use smithay_client_toolkit::shell::wlr_layer::LayerShell;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_compositor, wl_keyboard, wl_pointer};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
pub(super) struct WaylandState {
    pub(super) registry_state: RegistryState,
    pub(super) seat_state: SeatState,
    pub(super) output_state: OutputState,
    /// Logical height of the output selected by the compositor.
    pub(super) output_height: i32,

    // Globals kept alive so the surface can be (re)created on each show.
    pub(super) compositor: wl_compositor::WlCompositor,
    pub(super) layer_shell: LayerShell,
    pub(super) viewporter: WpViewporter,
    /// Prefer the surface fractional scale to the integer output fallback.
    pub(super) fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    pub(super) background_manager: Option<ExtBackgroundEffectManagerV1>,
    pub(super) blur_supported: bool,
    /// Last output scale reported by the compositor (`None` until the first
    /// `preferred_scale`). Applied at initialization or the next frame.
    pub(super) preferred_scale: Option<f32>,
    /// Diagnostic: whether the current show has seen its first configure yet, so
    /// we can log the ordering of `preferred_scale` vs the first `configure`.
    pub(super) first_configure_seen: bool,
}

pub(super) struct LiveConfig {
    // Loaded from config at startup.
    pub(super) glass_params: GlassParams,
    pub(super) surface_width: i32,
    /// Vertical placement: 0.0 = top, 0.5 = centered.
    pub(super) vertical_anchor: f32,
    /// Config file identity for live reload, including atomic replacements.
    pub(super) path: Option<PathBuf>,
    pub(super) stamp: Option<ConfigStamp>,
}

/// A single default activation, tied to the exact query and mode that
/// received Enter. Never wait for a worker on the Wayland thread.
pub(super) struct PendingEnter {
    mode: Mode,
    query: String,
    deadline: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum EnterProgress {
    Wait,
    Activate,
    Cancel,
    Expired,
}

impl PendingEnter {
    pub(super) fn new(mode: Mode, query: &str, now: Instant) -> Self {
        Self {
            mode,
            query: query.to_owned(),
            deadline: now + Duration::from_secs(5),
        }
    }

    pub(super) fn matches(&self, mode: Mode, query: &str) -> bool {
        self.mode == mode && self.query == query
    }

    pub(super) fn progress(
        &self,
        mode: Mode,
        query: &str,
        pending: bool,
        now: Instant,
    ) -> EnterProgress {
        if !self.matches(mode, query) {
            EnterProgress::Cancel
        } else if now >= self.deadline {
            EnterProgress::Expired
        } else if pending {
            EnterProgress::Wait
        } else {
            EnterProgress::Activate
        }
    }
}

pub(super) struct InputState {
    pub(super) pointer: Option<wl_pointer::WlPointer>,
    pub(super) keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Cursor-shape protocol: switches the pointer to a "hand" over clickable
    /// elements. `manager` is `None` if the compositor lacks the protocol.
    pub(super) cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    pub(super) cursor_shape_device: Option<WpCursorShapeDeviceV1>,
    /// Latest pointer enter/press serial (needed to set the cursor shape).
    pub(super) pointer_serial: u32,
    /// Whether the pointer currently shows the "hand" (avoids redundant sets).
    pub(super) pointer_shape: Option<Shape>,
    /// Held key for manual key-repeat (arrows + backspace), plus its timing.
    pub(super) held_key: Option<(Keysym, u32)>,
    pub(super) keyboard_ctrl: bool,
    pub(super) keyboard_shift: bool,
    pub(super) repeat_timing: Option<(Duration, Duration)>,
    pub(super) pending_paste: Option<std::sync::mpsc::Receiver<Option<String>>>,
    pub(super) paste_cancelled: bool,
    pub(super) pending_enter: Option<PendingEnter>,
    pub(super) enter_expired: bool,
    pub(super) nav_press: Instant,
    pub(super) nav_last: Instant,
}

impl InputState {
    pub(super) fn new(cursor_shape_manager: Option<WpCursorShapeManagerV1>) -> Self {
        Self {
            pointer: None,
            keyboard: None,
            cursor_shape_manager,
            cursor_shape_device: None,
            pointer_serial: 0,
            pointer_shape: None,
            held_key: None,
            keyboard_ctrl: false,
            keyboard_shift: false,
            repeat_timing: Some((Duration::from_millis(250), Duration::from_millis(28))),
            pending_paste: None,
            paste_cancelled: false,
            pending_enter: None,
            enter_expired: false,
            nav_press: Instant::now(),
            nav_last: Instant::now(),
        }
    }
    /// Ignore a pending reply from the previous show, keeping the channel
    /// until it is drained. Seat devices and repeat timing stay attached.
    pub(super) fn cancel(&mut self) {
        self.held_key = None;
        self.keyboard_ctrl = false;
        self.keyboard_shift = false;
        self.paste_cancelled = true;
        self.clear_enter();
    }

    pub(super) fn clear_enter(&mut self) -> bool {
        let pending = self.pending_enter.take().is_some();
        let expired = std::mem::take(&mut self.enter_expired);
        pending || expired
    }
}
pub(super) struct ListFeedback {
    /// Reference time for the caret blink phase (reset on keystroke).
    pub(super) caret_clock: Instant,
    /// Last caret alpha pushed to the renderer (skip redundant re-renders so the
    /// panel isn't redrawn every tick while the caret is solid).
    pub(super) last_caret_alpha: f32,
    /// Selection "lift" animation (icon+tile grow, hint slide-in): a 0→1 factor
    /// that ramps in on every selection change, from `sel_anim`.
    pub(super) sel_grow: f32,
    pub(super) sel_anim: Instant,
    /// Pointer is currently over the calculator card's copy button (drives its
    /// hover highlight in the shader).
    pub(super) copy_hover: bool,
    /// Result row the mouse is currently hovering (subtle highlight + "↵ open"),
    /// independent of the keyboard selection. `None` = not over a hoverable row.
    pub(super) hovered_row: Option<usize>,

    /// List stagger-reveal: rows fade in one after another, but ONLY for the
    /// first list shown after the launcher opens. `revealing` gates the running
    /// animation; `reveal_armed` (set on show, consumed on the first list) makes
    /// it fire once per open — never on mode switches or typing.
    pub(super) revealing: bool,
    pub(super) reveal_anim: Instant,
    pub(super) reveal_armed: bool,
}

impl Default for ListFeedback {
    fn default() -> Self {
        Self {
            caret_clock: Instant::now(),
            last_caret_alpha: -1.0,
            sel_grow: 1.0,
            sel_anim: Instant::now() - Duration::from_secs(1),
            copy_hover: false,
            hovered_row: None,
            revealing: false,
            reveal_anim: Instant::now(),
            reveal_armed: false,
        }
    }
}

#[derive(Default)]
pub(super) struct ScrollState {
    /// Smooth scroll (logical px the results are shifted up by): animated
    /// current value easing toward the target.
    pub(super) offset: f32,
    pub(super) target: f32,
    pub(super) tick_at: Option<Instant>,
    /// Pointer's relative position within the grabbed scrollbar thumb.
    pub(super) drag: Option<f32>,
    pub(super) end_pinned: bool,
}

pub(super) struct PanelMotion {
    /// Panel-height animation (design px): the shell grows/shrinks smoothly as
    /// results appear/disappear. `height` is the live height driven toward
    /// `to` from `from`, started at `started`.
    pub(super) height: f32,
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) started: Instant,
    // Positive only during the compact-to-results spring; keep ticking
    // through the first target crossing until the final frame settles.
    pub(super) spring: f32,
}

impl Default for PanelMotion {
    fn default() -> Self {
        Self {
            height: SURFACE_HEIGHT as f32,
            from: SURFACE_HEIGHT as f32,
            to: SURFACE_HEIGHT as f32,
            started: Instant::now(),
            spring: 0.0,
        }
    }
}

pub(super) struct WindowMotion {
    /// Spawn animation gate. `intro_active` = a spawn is in progress.
    /// `intro_armed` = the surface isn't on screen yet, so hold the animation at
    /// t=0; the clock (`intro_anim`) starts on the first renderable frame so the
    /// animation plays from when the launcher actually appears, not from the key
    /// press (which is a compositor round-trip earlier).
    pub(super) intro_active: bool,
    pub(super) intro_armed: bool,
    pub(super) intro_anim: Instant,
    pub(super) close_anim: Option<(Instant, [f32; 4])>,
}

impl Default for WindowMotion {
    fn default() -> Self {
        Self {
            intro_active: false,
            intro_armed: false,
            intro_anim: Instant::now(),
            close_anim: None,
        }
    }
}

pub(super) struct ModeMotion {
    /// Mode-highlight animation: current fractional position, and the tween
    /// endpoints + start time for the liquid move between segments.
    pub(super) position: f32,
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) started: Instant,
    /// Tab owns input until the final frame of its mode transition is submitted.
    pub(super) tab_input_locked: bool,
    /// Restore the previous browse/query after dismissing the mode chooser.
    pub(super) chooser_resume: bool,
    pub(super) merging: bool,
    pub(super) merge_list_height: f32,
    pub(super) merge_query_dirty: bool,
}

impl Default for ModeMotion {
    fn default() -> Self {
        Self {
            position: 0.0,
            from: 0.0,
            to: 0.0,
            started: Instant::now(),
            tab_input_locked: false,
            chooser_resume: false,
            merging: false,
            merge_list_height: BAR_H,
            merge_query_dirty: false,
        }
    }
}

#[cfg(test)]
#[test]
fn cancel_drops_modifiers_but_keeps_seat_timing_and_pending_reply() {
    let mut input = InputState::new(None);
    input.keyboard_ctrl = true;
    input.keyboard_shift = true;
    input.repeat_timing = None;
    input.pending_paste = Some(std::sync::mpsc::channel().1);
    input.cancel();
    assert!(!input.keyboard_ctrl && !input.keyboard_shift);
    assert!(input.repeat_timing.is_none());
    assert!(input.paste_cancelled && input.pending_paste.is_some());
}

#[cfg(test)]
mod enter_tests {
    use super::*;

    #[test]
    fn deferred_enter_waits_for_current_query_and_expires() {
        let now = Instant::now();
        let request = PendingEnter::new(Mode::Files, "report", now);
        assert_eq!(
            request.progress(Mode::Files, "report", true, now),
            EnterProgress::Wait
        );
        assert_eq!(
            request.progress(Mode::Files, "report", false, now),
            EnterProgress::Activate
        );
        assert_eq!(
            request.progress(Mode::Files, "reports", false, now),
            EnterProgress::Cancel
        );
        assert_eq!(
            request.progress(Mode::All, "report", false, now),
            EnterProgress::Cancel
        );
        assert_eq!(
            request.progress(Mode::Files, "report", true, now + Duration::from_secs(5)),
            EnterProgress::Expired
        );
        assert_eq!(
            request.progress(Mode::Files, "report", false, now + Duration::from_secs(6)),
            EnterProgress::Expired
        );
    }
}
