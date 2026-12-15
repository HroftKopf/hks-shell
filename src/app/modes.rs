//! Reversible transitions between the mode chooser and result list.

use super::{App, RESULTS_END_PAD};
use crate::animation::progress;
use crate::renderer::{BAR_H, RESULTS_TOP, ROW_H};
use crate::search::Mode;
use std::time::Instant;

impl App {
    pub(super) fn mode_chooser_active(&self) -> bool {
        self.modes.merging || self.modes.to > 0.0 || self.modes.position > 0.0
    }

    pub(super) fn mode_animating(&self) -> bool {
        self.modes.merging || (self.modes.position - self.modes.to).abs() > 0.00001
    }

    pub(super) fn tick_mode(&mut self) {
        if self.ui.is_none() || !self.mode_animating() {
            return;
        }
        // Compact chooser keeps the existing result layout unchanged.
        if !self.modes.merging && self.modes.to > 0.0 && self.panel.height > BAR_H + 0.01 {
            self.modes.started = Instant::now();
            return;
        }
        let base = if self.modes.merging {
            crate::renderer::mode_selector::MERGE_DURATION
        } else {
            crate::renderer::mode_selector::DURATION
        };
        let duration = base * (self.modes.to - self.modes.from).abs().max(0.05);
        let t = progress(self.modes.started.elapsed().as_secs_f32(), duration);
        self.modes.position = self.modes.from + (self.modes.to - self.modes.from) * t;
        if t >= 1.0 || (self.modes.position - self.modes.to).abs() <= 0.00001 {
            self.modes.position = self.modes.to;
        }
        let finished = self.modes.position == self.modes.to;
        if self.modes.merging {
            // mode_pos=1 means chooser, 0 means list. Height, body width,
            // droplets and content all sample the same reversible phase.
            let phase = 1.0 - self.modes.position;
            let available = (self.wayland.output_height as f32
                - (self.wayland.output_height as f32 * self.config.vertical_anchor).floor()
                - 8.0)
                .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
            let extra = self
                .ui
                .as_ref()
                .and_then(|u| u.canvas_height)
                .map_or(0.0, |capacity| {
                    crate::renderer::mode_selector::merge_extra(self.modes.merge_list_height)
                        .min((available - self.modes.merge_list_height).max(0.0))
                        .min((capacity as f32 - self.modes.merge_list_height).max(0.0))
                });
            self.panel.height = crate::renderer::mode_selector::merge_height_with_extra(
                phase,
                self.modes.merge_list_height,
                extra,
            );
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_mode_highlight(self.launcher.mode.index() as f32, self.modes.position, true);
            }
            self.set_panel_height(self.panel.height.round() as i32);
            if finished {
                self.modes.merging = false;
                self.panel.spring = 0.0;
                self.panel.from = self.panel.height;
                self.panel.to = self.panel.height;
                self.modes.merge_list_height = BAR_H;
                if self.modes.to > 0.0 {
                    self.modes.chooser_resume = true;
                    self.launcher.results.clear();
                    self.launcher.render_rows.clear();
                    self.launcher.collapsing = false;
                    self.scroll.offset = 0.0;
                    self.scroll.target = 0.0;
                    self.scroll.end_pinned = false;
                } else {
                    self.modes.chooser_resume = false;
                    if std::mem::take(&mut self.modes.merge_query_dirty) {
                        self.on_query_changed();
                        return;
                    }
                }
                self.refresh();
            }
            self.dirty = true;
            return;
        }
        if let Some(renderer) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
            renderer.set_mode_highlight(
                self.launcher.mode.index() as f32,
                self.modes.position,
                false,
            );
        }
        self.dirty = true;
        if finished && self.modes.to == 0.0 {
            self.finish_mode_chooser();
        }
    }

    pub(super) fn retarget_merge(&mut self, to: f32) {
        if self.modes.to == to {
            return;
        }
        self.modes.from = self.modes.position;
        self.modes.to = to;
        self.modes.started = Instant::now();
        self.panel.to = if to > 0.0 {
            BAR_H
        } else {
            self.modes.merge_list_height
        };
        self.dirty = true;
    }

    pub(super) fn cycle_mode_chooser(&mut self, backward: bool) {
        self.activation.dismiss();
        if self.modes.tab_input_locked {
            return;
        }
        self.modes.tab_input_locked = true;
        self.input.held_key = None;
        self.scroll.drag = None;
        self.scroll.target = self.scroll.offset;
        self.scroll.tick_at = None;
        self.scroll.end_pinned = false;
        self.update_scrollbar_hover(None);
        self.update_mode_hover(None);
        if self.modes.merging {
            self.retarget_merge(if self.modes.to == 0.0 { 1.0 } else { 0.0 });
            return;
        }
        if self.modes.to == 0.0 {
            self.end_intro();
            if !self.launcher.results.is_empty()
                && self.panel.height > BAR_H + 0.5
                && self.modes.position == 0.0
            {
                // Retain the mounted rows and current scroll offset until
                // the reverse completes. A second Tab can restore them.
                self.modes.merging = true;
                self.modes.merge_list_height = self.panel.height;
                self.modes.merge_query_dirty = false;
                self.modes.chooser_resume = true;
                self.feedback.revealing = false;
                self.scroll.target = self.scroll.offset;
                self.scroll.tick_at = None;
                self.scroll.end_pinned = false;
                self.feedback.hovered_row = None;
                self.feedback.copy_hover = false;
                self.modes.from = 0.0;
                self.modes.to = 1.0;
                self.set_panel_target(BAR_H);
                self.modes.started = Instant::now();
                return;
            }
            self.modes.chooser_resume |=
                !self.launcher.results.is_empty() || self.launcher.collapsing;
            if !self.launcher.results.is_empty() {
                self.launcher.render_rows = std::mem::take(&mut self.launcher.results);
                self.launcher.collapsing = true;
            }
            self.feedback.revealing = false;
            self.feedback.hovered_row = None;
            self.feedback.copy_hover = false;
            self.modes.from = self.modes.position;
            self.modes.to = 1.0;
            self.modes.started = Instant::now();
            self.set_panel_target(BAR_H);
            return;
        }
        self.launcher.mode = if backward {
            self.launcher.mode.prev()
        } else {
            self.launcher.mode.next()
        };
        self.refresh();
    }

    pub(super) fn close_mode_chooser(&mut self, reset: bool, resume: bool) {
        if self.modes.merging {
            if !reset {
                self.retarget_merge(0.0);
            }
            return;
        }
        if reset {
            self.launcher.mode = Mode::All;
        }
        self.modes.chooser_resume |= resume;
        let into_list = self.modes.chooser_resume
            || self.launcher.mode != Mode::All
            || !self.launcher.query.is_empty();
        self.modes.from = self.modes.position;
        self.modes.to = 0.0;
        self.modes.started = Instant::now();
        if self.modes.position == 0.0 {
            self.finish_mode_chooser();
        } else if into_list && self.modes.position >= 0.999 && self.panel.height <= BAR_H + 0.01 {
            self.modes.merging = true;
            self.modes.merge_list_height = BAR_H;
            self.modes.merge_query_dirty = false;
            self.modes.chooser_resume = false;
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    fn finish_mode_chooser(&mut self) {
        let resume = std::mem::take(&mut self.modes.chooser_resume);
        if resume || self.launcher.mode != Mode::All || !self.launcher.query.is_empty() {
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    pub(super) fn mode_button_at(&self, x: f32, y: f32) -> Option<Mode> {
        if self.modes.merging || self.modes.to == 0.0 {
            return None;
        }
        crate::renderer::mode_selector::hit(
            self.config.surface_width as f32,
            self.modes.position,
            x,
            y,
        )
        .map(|i| crate::search::MODES[i + 1])
    }
}
