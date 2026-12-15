//! Panel height, opening and closing animation geometry.

use super::{
    App, INFO_END_PAD, MAX_ROWS, RESULTS_END_PAD, SINGLE_RESULT_END_PAD, WindowPhase, on_screen,
};
use crate::animation::{cubic_bezier, progress};
use crate::renderer::{BAR_H, RESULTS_TOP, ROW_H, row_offset};
use crate::search::{Action, ResultSource};
use smithay_client_toolkit::shell::WaylandSurface;
use std::time::{Duration, Instant};

/// The opening stretch and fade share a clock. The first frame starts
/// transparent at 115% width and 95% height.
const INTRO_DUR: f32 = 0.230;
pub(super) const CLOSE_DUR: f32 = 0.100;
pub(super) const CLOSE_BLUR_DELAY: Duration = Duration::from_millis(60);

pub(super) fn opening_pose(t: f32) -> [f32; 4] {
    let p = (t / INTRO_DUR).clamp(0.0, 1.0);
    let e = if p == 0.0 || p == 1.0 {
        p
    } else {
        cubic_bezier(0.16, 1.0, 0.3, 1.0, p)
    };
    let f = (t / 0.100).clamp(0.0, 1.0);
    [
        1.15 - 0.15 * e,
        0.95 + 0.05 * e,
        1.0 - (1.0 - f).powi(3),
        0.0,
    ]
}

#[cfg(test)]
#[test]
fn opening_pose_is_monotone() {
    assert_eq!(opening_pose(0.0), [1.15, 0.95, 0.0, 0.0]);
    assert_eq!(opening_pose(INTRO_DUR), [1.0, 1.0, 1.0, 0.0]);
    assert_eq!(opening_pose(0.100)[2], 1.0);
    for i in 0..230 {
        let a = opening_pose(i as f32 / 1000.0);
        let b = opening_pose((i + 1) as f32 / 1000.0);
        assert!(b[0] <= a[0] && b[1] >= a[1] && b[2] >= a[2]);
    }
}

impl App {
    /// Height the panel needs to show the current results (grows downward).
    pub(super) fn target_height(&self) -> i32 {
        let rows = self.launcher.results.len().min(MAX_ROWS);
        if rows == 0 {
            BAR_H as i32
        } else {
            // A little extra breathing room below a calculator answer card.
            let calc_pad = if self
                .launcher
                .results
                .first()
                .is_some_and(|r| r.source == ResultSource::Calculator)
            {
                5.0
            } else {
                0.0
            };
            // A tall/wrapped calculator answer grows the card downward; grow the
            // panel by the same amount (0 for a normal answer or non-calc rows).
            let calc_grow = self
                .ui
                .as_ref()
                .and_then(|u| u.renderer.as_ref())
                .map(|r| r.calc_grow())
                .unwrap_or(0.0);
            let end_pad = if self.launcher.results.len() == 1
                && matches!(&self.launcher.results[0].action, Action::None)
            {
                INFO_END_PAD
            } else if self.launcher.results.len() == 1
                && self.launcher.results[0].source != ResultSource::Calculator
            {
                SINGLE_RESULT_END_PAD
            } else {
                RESULTS_END_PAD
            };
            let natural = RESULTS_TOP
                + row_offset(rows, self.browse_separator().filter(|&s| s < rows))
                + end_pad
                + calc_pad
                + calc_grow;
            // Keep the content (not the transparent shadow) on the output.
            // Short screens simply show fewer rows with the same scroll math.
            let available = (self.wayland.output_height as f32
                - (self.wayland.output_height as f32 * self.config.vertical_anchor).floor()
                - 8.0)
                .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
            natural.min(available).ceil() as i32
        }
    }

    /// Current spawn-animation clock in seconds, or `None` when no spawn is
    /// running (or it's finished). While `intro_armed` (surface not yet on
    /// screen) it's pinned at 0 so the panel sits at the opened state until the
    /// first visible frame starts the real clock.
    pub(super) fn intro_t(&self) -> Option<f32> {
        if !self.transition.intro_active {
            return None;
        }
        let t = if self.transition.intro_armed {
            0.0
        } else {
            self.transition.intro_anim.elapsed().as_secs_f32()
        };
        if t >= INTRO_DUR { None } else { Some(t) }
    }

    // The animation is a GPU composition transform, not a Wayland resize.
    pub(super) fn intro_offset(&self) -> (i32, i32) {
        (0, 0)
    }

    /// Apply a concrete panel height (design px): rebuild the rounded blur
    /// region to match and resize the surface, folding in the intro stretch
    /// offset. The compositor's configure then drives the redraw (resize
    /// renderer + render). Returns `true` if it actually committed a resize
    /// (so the caller knows whether a redraw is already coming).
    pub(super) fn set_panel_height(&mut self, h: i32) -> bool {
        if let Some(ui) = self.ui.as_mut()
            && ui.canvas_height.is_some()
        {
            ui.surface_height = h;
            if let Some(r) = ui.renderer.as_mut() {
                r.resize(ui.surface_width as u32, h.max(1) as u32);
                r.set_visual_height(self.panel.height);
            }
            // A fractional height change also moves the scrollbar endpoint.
            self.refresh_visual();
            return false;
        }
        let (dw, dh) = self.intro_offset();
        let padding = self.ui.as_ref().unwrap().padding;
        let on_w = on_screen(self.ui.as_ref().unwrap().surface_width) + dw + 2 * padding;
        let on_h = on_screen(h) + dh + 2 * padding;
        // Keep the design height current, but skip the actual resize when the
        // on-screen size is unchanged: the stretch spans only ~15 integer
        // widths, so most animation frames map to the same size — committing
        // each would make the compositor re-blur for nothing (the lag source).
        // The sub-pixel motion between those steps is drawn in-buffer instead.
        self.ui.as_mut().unwrap().surface_height = h;
        if (on_w, on_h) == self.last_commit_wh {
            return false;
        }
        self.last_commit_wh = (on_w, on_h);
        let ui = self.ui.as_mut().unwrap();
        // NOTE: do NOT set the viewport destination here. The buffer is resized
        // in `configure` (async); setting the destination ahead of that resize
        // makes the current buffer stretch to the new size until it catches up
        // (was causing a vertical stretch of all content as the list grew). The
        // destination is set in `configure`, paired with the buffer resize; the
        // open stretch's smoothness comes from the sub-pixel `content_scale_x`.
        ui.layer_surface
            .set_size(on_w.max(1) as u32, on_h.max(1) as u32);
        ui.layer_surface.commit();
        true
    }

    /// Aim the panel-height tween at `target` (design px). If it's already the
    /// target, redraw the content now; otherwise start the tween (driven
    /// frame-by-frame in `tick_panel`).
    pub(super) fn set_panel_target(&mut self, target: f32) {
        if self.ui.is_none() {
            return;
        }
        // The merge has stationary droplets while the body changes height.
        // On fractional outputs a per-frame surface resize changes the raster
        // ratio and asynchronous configure can stretch the old buffer. Promote
        // to the existing fixed-canvas path once, before the first merge frame.
        // Keep it for this open session; demoting mid-animation would rescale
        // the surface again. Require the blur protocol which supplies the
        // matching input region for the unused transparent canvas.
        if self.modes.merging && self.modes.merge_list_height <= BAR_H && target > BAR_H {
            self.modes.merge_list_height = target;
        }
        let promote = self.modes.merging && self.modes.merge_list_height > BAR_H;
        // Only a plain compact -> results expansion springs. Reserve
        // physical backing space before starting, and never overshoot the
        // available output area. Legacy per-frame resize stays monotonic.
        let retarget = (target - self.panel.to).abs() > 0.5;
        let available = (self.wayland.output_height as f32
            - (self.wayland.output_height as f32 * self.config.vertical_anchor).floor()
            - 8.0)
            .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
        let spring = if retarget
            && !self.modes.merging
            && self.modes.position <= 0.00001
            && self.panel.height <= BAR_H + 0.5
            && target > BAR_H + 0.5
            && self
                .launcher
                .results
                .first()
                .is_some_and(|r| r.source != ResultSource::Calculator)
            && self.ui.as_ref().is_some_and(|ui| {
                ui.canvas_height.is_some()
                    || (ui.background_effect.is_some()
                        && std::env::var("HKS_FIXED_CANVAS").as_deref() != Ok("0"))
            }) {
            ((target - BAR_H) * 0.035)
                .min(8.0)
                .min((available - target).max(0.0))
        } else if !retarget && !self.modes.merging {
            self.panel.spring
        } else {
            0.0
        };
        if let Some(ui) = self.ui.as_mut() {
            let required = (target + spring)
                .max(if promote {
                    self.modes.merge_list_height
                        + 8.0_f32.min((available - self.modes.merge_list_height).max(0.0))
                } else {
                    BAR_H
                })
                .ceil() as i32;
            let grow = ui.canvas_height.is_some_and(|capacity| required > capacity);
            let enable = (promote || spring > 0.0)
                && ui.canvas_height.is_none()
                && ui.background_effect.is_some()
                && std::env::var("HKS_FIXED_CANVAS").as_deref() != Ok("0");
            if grow || enable {
                let capacity =
                    crate::renderer::scale::canvas_height(required.max(ui.surface_height));
                ui.canvas_height = Some(capacity);
                let (w, h) = (
                    on_screen(ui.surface_width) + 2 * ui.padding,
                    on_screen(capacity) + 2 * ui.padding,
                );
                ui.destination = (w, h);
                self.last_commit_wh = (w, h);
                ui.layer_surface.set_size(w as u32, h as u32);
                ui.layer_surface.commit();
                if let Some(r) = ui.renderer.as_mut() {
                    r.set_canvas_height(capacity as u32);
                    r.set_visual_height(self.panel.height);
                }
                ui.viewport.set_destination(w, h);
                ui.blur_key = None;
            }
        }
        if self.modes.merging && self.modes.merge_list_height > BAR_H {
            self.panel.spring = 0.0;
            self.panel.from = self.modes.merge_list_height;
            self.panel.to = if self.modes.to > 0.0 {
                BAR_H
            } else {
                self.modes.merge_list_height
            };
            self.refresh();
            self.modes.started = Instant::now();
            return;
        }
        if (target - self.panel.to).abs() > 0.5 {
            self.panel.from = self.panel.height;
            self.panel.to = target;
            self.panel.spring = spring;
            self.panel.started = Instant::now();
            self.refresh(); // publish changed content before presentation-only ticks
            self.tick_panel(); // kick the first frame immediately
        } else {
            self.refresh();
        }
    }

    /// Point the panel-height tween at the height the results need.
    pub(super) fn sync_panel(&mut self) {
        let target = self.target_height() as f32;
        self.set_panel_target(target);
    }

    /// Whether the panel is mid grow/shrink.
    pub(super) fn panel_animating(&self) -> bool {
        self.panel.spring > 0.0 || (self.panel.height - self.panel.to).abs() > 0.5
    }

    /// Ease the panel height toward its target each frame (§3.1: 190 ms,
    /// cubic-bezier(0.22, 0.61, 0.36, 1)). Resizes the surface per frame; the
    /// glass, shadow, blur region and content all grow together.
    pub(super) fn tick_panel(&mut self) {
        if self.ui.is_none() || self.modes.merging || !self.panel_animating() {
            return;
        }
        let t = self.panel.started.elapsed().as_secs_f32();
        let spring = self.panel.spring;
        let p = progress(
            t,
            if spring > 0.0 {
                crate::animation::LIST_EXPAND_SECONDS
            } else {
                0.19
            },
        );
        if spring > 0.0 {
            self.panel.height =
                crate::animation::list_height(self.panel.from, self.panel.to, spring, p);
        } else {
            let ease = cubic_bezier(0.22, 0.61, 0.36, 1.0, p);
            self.panel.height = self.panel.from + (self.panel.to - self.panel.from) * ease;
        }
        if p >= 1.0 || (spring == 0.0 && (self.panel.height - self.panel.to).abs() <= 0.5) {
            self.panel.height = self.panel.to;
            self.panel.spring = 0.0;
        }
        let h = self.panel.height.round() as i32;
        self.set_panel_height(h);

        // Collapse finished: drop the rows we kept mounted for the shrink.
        if self.launcher.collapsing && !self.panel_animating() {
            self.launcher.collapsing = false;
            self.launcher.render_rows.clear();
            self.refresh();
        }
    }

    /// Whether the spawn animation still needs frames (including while armed and
    /// waiting for the surface to appear).
    pub(super) fn ui_intro_animating(&self) -> bool {
        self.intro_t().is_some()
    }

    /// Drive the spawn animation each frame: push the scale + fade, resize on
    /// integer steps (blur follows) with the sub-pixel scale carrying motion
    /// between them, and redraw every frame (vsync-paced).
    pub(super) fn tick_intro(&mut self) {
        if self.window_phase != WindowPhase::Opening
            || self.ui.is_none()
            || !self.transition.intro_active
        {
            return;
        }
        // Hold at t=0 until the surface is actually on screen (renderer created
        // on the first configure); then start the clock so the animation plays
        // from the first VISIBLE frame, not from the earlier key press.
        let has_renderer = self.ui.as_ref().is_some_and(|u| u.renderer.is_some());
        if !has_renderer {
            return;
        }
        if self.transition.intro_armed {
            self.transition.intro_anim = Instant::now();
            self.transition.intro_armed = false;
        }
        let done = self.transition.intro_anim.elapsed().as_secs_f32() >= INTRO_DUR;
        let pose = opening_pose(self.transition.intro_anim.elapsed().as_secs_f32());
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_transition(pose);
        }
        self.render_now();
        if done {
            self.transition.intro_active = false; // settled at rest, scale/fade reset to 1.0
        }
    }

    /// Snap the open stretch to rest immediately (content scale back to 1.0).
    /// Used when the user interacts before it finishes.
    pub(super) fn end_intro(&mut self) {
        if !self.transition.intro_active {
            return;
        }
        self.transition.intro_active = false;
        self.transition.intro_armed = false;
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            r.set_transition([1.0, 1.0, 1.0, 0.0]);
        }
        self.dirty = true;
    }
}
