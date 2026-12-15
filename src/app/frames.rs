//! Animation sampling, frame pacing and event loop timing.

use super::panel::CLOSE_DUR;
use super::{App, REVEAL_FADE, SEL_GROW_DUR};
use crate::animation::{cubic_bezier, progress};
use std::time::{Duration, Instant};

impl App {
    /// Whether the selection-lift animation is still playing.
    pub(super) fn sel_grow_animating(&self) -> bool {
        self.feedback.sel_anim.elapsed().as_secs_f32() < SEL_GROW_DUR
    }

    /// Ease the selection lift toward full each frame (icon/tile grow, hint).
    fn tick_sel_grow(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let p = progress(self.feedback.sel_anim.elapsed().as_secs_f32(), SEL_GROW_DUR);
        // Slight overshoot (same family as the mode indicator).
        let g = cubic_bezier(0.34, 1.2, 0.5, 1.0, p);
        if (g - self.feedback.sel_grow).abs() > 0.0005 {
            self.feedback.sel_grow = g;
            self.refresh_visual();
        }
    }

    /// Current reveal time to feed the renderer/shader: seconds since the list
    /// appeared while a reveal is playing, else the "idle" sentinel (all opaque).
    pub(super) fn reveal_t(&self) -> f32 {
        if self.feedback.revealing {
            self.feedback.reveal_anim.elapsed().as_secs_f32()
        } else {
            crate::renderer::REVEAL_IDLE
        }
    }

    /// Total duration of the current reveal (last row's start + its fade).
    fn reveal_total(&self) -> f32 {
        REVEAL_FADE
    }

    /// Whether the list stagger-reveal is still playing.
    pub(super) fn reveal_animating(&self) -> bool {
        self.feedback.revealing
            && self.feedback.reveal_anim.elapsed().as_secs_f32() < self.reveal_total()
    }

    /// Advance the list reveal each frame: fade rows in one after another, then
    /// snap to fully-opaque and stop.
    fn tick_reveal(&mut self) {
        if self.ui.is_none() || !self.feedback.revealing {
            return;
        }
        let done = self.feedback.reveal_anim.elapsed().as_secs_f32() >= self.reveal_total();
        let rt = if done {
            crate::renderer::REVEAL_IDLE
        } else {
            self.feedback.reveal_anim.elapsed().as_secs_f32()
        };
        if let Some(ui) = self.ui.as_mut()
            && let Some(renderer) = ui.renderer.as_mut()
        {
            renderer.apply_reveal(rt);
        }
        self.dirty = true;
        if done {
            self.feedback.revealing = false;
        }
    }

    pub(super) fn geometry_animating(&self) -> bool {
        self.ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .is_some_and(|r| r.geometry_animating())
    }

    fn tick_geometry(&mut self) {
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut())
            && r.tick_geometry()
        {
            self.dirty = true;
        }
    }

    /// Animation sampling order is unchanged, with a single subsequent present.
    pub(super) fn scope_icon_animating(&self) -> bool {
        self.ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .is_some_and(|r| r.scope_icon_animating())
    }

    pub fn tick_animations(&mut self) {
        self.poll_activation();
        if self.ui.is_none() {
            return;
        }
        if let Some((start, pose)) = self.transition.close_anim {
            let p = (start.elapsed().as_secs_f32() / CLOSE_DUR).clamp(0.0, 1.0);
            if p >= 1.0 {
                self.hide_now();
                return;
            }
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_transition([pose[0], pose[1], pose[2] * (1.0 - p), 12.0 * p]);
            }
            self.dirty = true;
            return;
        }
        self.tick_key_repeat();
        if self.frame_waiting() {
            return;
        }
        self.tick_scroll();
        self.tick_mode();
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut())
            && r.tick_scope_icon()
        {
            self.dirty = true;
        }
        self.tick_sel_grow();
        self.tick_panel();
        self.tick_reveal();
        self.tick_intro();
        self.tick_geometry();
    }

    fn needs_animation_frames(&self) -> bool {
        self.transition.close_anim.is_some()
            || self.key_held()
            || (!self.frame_waiting()
                && (self.scrolling()
                    || self.mode_animating()
                    || self.sel_grow_animating()
                    || self.panel_animating()
                    || self.reveal_animating()
                    || self.ui_intro_animating()
                    || self.geometry_animating()
                    || self.scope_icon_animating()))
    }

    pub(super) fn frame_waiting(&self) -> bool {
        if self.transition.close_anim.is_some() {
            return false;
        }
        self.ui.as_ref().is_some_and(|ui| {
            ui.frame_pacing && ui.frame_callback.is_some() && ui.frame_gate.waiting(Instant::now())
        })
    }

    pub fn frame_poll_budget(&self, elapsed: Duration) -> Duration {
        let normal = crate::frame::poll_budget(
            self.has_ui(),
            self.has_ui() && (self.activation.pending() || self.needs_animation_frames()),
            elapsed,
        );
        let Some(ui) = self.ui.as_ref() else {
            return normal;
        };
        if !ui.frame_pacing || self.transition.close_anim.is_some() {
            return normal;
        }
        if let Some(wait) = ui.frame_gate.remaining(Instant::now()) {
            return normal.min(wait);
        }
        if self.dirty && ui.renderer.is_some() {
            return Duration::ZERO;
        }
        normal
    }
}
