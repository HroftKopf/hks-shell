//! Reversible transitions between the mode chooser and result list.

use super::{App, RESULTS_END_PAD};
use crate::animation::progress;
use crate::renderer::{BAR_H, RESULTS_TOP, ROW_H};
use crate::search::Mode;
use std::time::Instant;

impl App {
    pub(super) fn mode_chooser_active(&self) -> bool {
        self.mode_merging || self.mode_to > 0.0 || self.mode_pos > 0.0
    }

    pub(super) fn mode_animating(&self) -> bool {
        self.mode_merging || (self.mode_pos - self.mode_to).abs() > 0.00001
    }

    pub(super) fn tick_mode(&mut self) {
        if self.ui.is_none() || !self.mode_animating() {
            return;
        }
        // Compact chooser keeps the existing result layout unchanged.
        if !self.mode_merging && self.mode_to > 0.0 && self.panel_h > BAR_H + 0.01 {
            self.mode_anim = Instant::now();
            return;
        }
        let base = if self.mode_merging {
            crate::renderer::mode_selector::MERGE_DURATION
        } else {
            crate::renderer::mode_selector::DURATION
        };
        let duration = base * (self.mode_to - self.mode_from).abs().max(0.05);
        let t = progress(self.mode_anim.elapsed().as_secs_f32(), duration);
        self.mode_pos = self.mode_from + (self.mode_to - self.mode_from) * t;
        if t >= 1.0 || (self.mode_pos - self.mode_to).abs() <= 0.00001 {
            self.mode_pos = self.mode_to;
        }
        let finished = self.mode_pos == self.mode_to;
        if self.mode_merging {
            // mode_pos=1 means chooser, 0 means list. Height, body width,
            // droplets and content all sample the same reversible phase.
            let phase = 1.0 - self.mode_pos;
            let available = (self.output_height as f32
                - (self.output_height as f32 * self.vertical_anchor).floor()
                - 8.0)
                .max(RESULTS_TOP + ROW_H + RESULTS_END_PAD);
            let extra = self
                .ui
                .as_ref()
                .and_then(|u| u.canvas_height)
                .map_or(0.0, |capacity| {
                    crate::renderer::mode_selector::merge_extra(self.merge_list_height)
                        .min((available - self.merge_list_height).max(0.0))
                        .min((capacity as f32 - self.merge_list_height).max(0.0))
                });
            self.panel_h = crate::renderer::mode_selector::merge_height_with_extra(
                phase,
                self.merge_list_height,
                extra,
            );
            if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut()) {
                r.set_mode_highlight(self.launcher.mode.index() as f32, self.mode_pos, true);
            }
            self.set_panel_height(self.panel_h.round() as i32);
            if finished {
                self.mode_merging = false;
                self.panel_spring = 0.0;
                self.panel_from = self.panel_h;
                self.panel_to = self.panel_h;
                self.merge_list_height = BAR_H;
                if self.mode_to > 0.0 {
                    self.chooser_resume = true;
                    self.launcher.results.clear();
                    self.launcher.render_rows.clear();
                    self.launcher.collapsing = false;
                    self.scroll_px = 0.0;
                    self.scroll_target = 0.0;
                    self.scroll_end_pinned = false;
                } else {
                    self.chooser_resume = false;
                    if std::mem::take(&mut self.merge_query_dirty) {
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
            renderer.set_mode_highlight(self.launcher.mode.index() as f32, self.mode_pos, false);
        }
        self.dirty = true;
        if finished && self.mode_to == 0.0 {
            self.finish_mode_chooser();
        }
    }

    pub(super) fn retarget_merge(&mut self, to: f32) {
        if self.mode_to == to {
            return;
        }
        self.mode_from = self.mode_pos;
        self.mode_to = to;
        self.mode_anim = Instant::now();
        self.panel_to = if to > 0.0 {
            BAR_H
        } else {
            self.merge_list_height
        };
        self.dirty = true;
    }

    pub(super) fn cycle_mode_chooser(&mut self, backward: bool) {
        if self.tab_input_locked {
            return;
        }
        self.tab_input_locked = true;
        self.held_key = None;
        self.scrollbar_drag = None;
        self.scroll_target = self.scroll_px;
        self.scroll_tick_at = None;
        self.scroll_end_pinned = false;
        self.update_scrollbar_hover(None);
        self.update_mode_hover(None);
        if self.mode_merging {
            self.retarget_merge(if self.mode_to == 0.0 { 1.0 } else { 0.0 });
            return;
        }
        if self.mode_to == 0.0 {
            self.end_intro();
            if !self.launcher.results.is_empty()
                && self.panel_h > BAR_H + 0.5
                && self.mode_pos == 0.0
            {
                // Retain the mounted rows and current scroll offset until
                // the reverse completes. A second Tab can restore them.
                self.mode_merging = true;
                self.merge_list_height = self.panel_h;
                self.merge_query_dirty = false;
                self.chooser_resume = true;
                self.revealing = false;
                self.scroll_target = self.scroll_px;
                self.scroll_tick_at = None;
                self.scroll_end_pinned = false;
                self.hovered_row = None;
                self.copy_hover = false;
                self.mode_from = 0.0;
                self.mode_to = 1.0;
                self.set_panel_target(BAR_H);
                self.mode_anim = Instant::now();
                return;
            }
            self.chooser_resume |= !self.launcher.results.is_empty() || self.launcher.collapsing;
            if !self.launcher.results.is_empty() {
                self.launcher.render_rows = std::mem::take(&mut self.launcher.results);
                self.launcher.collapsing = true;
            }
            self.revealing = false;
            self.hovered_row = None;
            self.copy_hover = false;
            self.mode_from = self.mode_pos;
            self.mode_to = 1.0;
            self.mode_anim = Instant::now();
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
        if self.mode_merging {
            if !reset {
                self.retarget_merge(0.0);
            }
            return;
        }
        if reset {
            self.launcher.mode = Mode::All;
        }
        self.chooser_resume |= resume;
        let into_list = self.chooser_resume
            || self.launcher.mode != Mode::All
            || !self.launcher.query.is_empty();
        self.mode_from = self.mode_pos;
        self.mode_to = 0.0;
        self.mode_anim = Instant::now();
        if self.mode_pos == 0.0 {
            self.finish_mode_chooser();
        } else if into_list && self.mode_pos >= 0.999 && self.panel_h <= BAR_H + 0.01 {
            self.mode_merging = true;
            self.merge_list_height = BAR_H;
            self.merge_query_dirty = false;
            self.chooser_resume = false;
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    fn finish_mode_chooser(&mut self) {
        let resume = std::mem::take(&mut self.chooser_resume);
        if resume || self.launcher.mode != Mode::All || !self.launcher.query.is_empty() {
            self.on_query_changed();
        } else {
            self.refresh();
        }
    }

    pub(super) fn mode_button_at(&self, x: f32, y: f32) -> Option<Mode> {
        if self.mode_merging || self.mode_to == 0.0 {
            return None;
        }
        crate::renderer::mode_selector::hit(self.surface_width as f32, self.mode_pos, x, y)
            .map(|i| crate::search::MODES[i + 1])
    }
}
