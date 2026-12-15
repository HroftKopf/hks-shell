//! Scroll physics, viewport limits, scrollbar layout and dragging.

use super::{App, INFO_END_PAD, RESULTS_END_PAD};
use crate::renderer::{BAR_H, RESULTS_TOP, ROW_H, row_offset, scrollbar_track_bottom};
use crate::search::ResultSource;
use std::time::Instant;

impl App {
    /// Use the committed visible height once settled, rather than assuming
    /// the requested height and the current renderer extent are identical.
    pub(super) fn scroll_view_height(&self) -> f32 {
        if self.modes.merging && self.modes.merge_list_height > BAR_H {
            return self.modes.merge_list_height;
        }
        if self.launcher.collapsing {
            return self.panel.from.max(self.panel.to);
        }
        let target = self.target_height() as f32;
        if self.panel_animating() {
            return target;
        }
        self.ui.as_ref().map_or(target, |ui| {
            let actual = ui
                .renderer
                .as_ref()
                .map_or(ui.surface_height as f32, |r| r.visible_panel_height());
            target.min(actual).min(self.panel.height)
        })
    }

    pub(super) fn browse_separator(&self) -> Option<usize> {
        let rows = if self.launcher.collapsing {
            &self.launcher.render_rows
        } else {
            &self.launcher.results
        };
        self.launcher.separator_before.filter(|&s| {
            s > 0
                && s < rows.len()
                && !rows
                    .first()
                    .is_some_and(|r| r.source == ResultSource::Calculator)
        })
    }

    /// Maximum scroll offset in logical px (0 when everything fits).
    pub(super) fn max_scroll_px(&self) -> f32 {
        result_scroll_limit(
            self.launcher.results.len(),
            self.scroll_view_height(),
            self.browse_separator(),
        )
    }

    // Preserve an explicitly reached end across configure/height changes.
    // Never force an arbitrary intermediate scroll position to the end.
    pub(super) fn reconcile_scroll_range(&mut self, max: f32) {
        (self.scroll.offset, self.scroll.target) = reconcile_scroll(
            self.scroll.offset,
            self.scroll.target,
            max,
            self.scroll.end_pinned && !self.launcher.collapsing,
        );
    }

    pub(super) fn report_scroll(&self, event: &str) {
        if std::env::var_os("HKS_SCROLL_DEBUG").is_none() {
            return;
        }
        let h = self.scroll_view_height();
        let actual = self
            .ui
            .as_ref()
            .and_then(|u| u.renderer.as_ref())
            .map_or(h, |r| r.visible_panel_height());
        let n = self.launcher.results.len();
        let max = self.max_scroll_px();
        let last_bottom = RESULTS_TOP + row_offset(n, self.browse_separator()) - self.scroll.offset;
        eprintln!(
            "[scroll-v3] {event}: rows={n} view={h:.2} renderer={actual:.2} offset={:.2} target={:.2} max={max:.2} last_bottom={last_bottom:.2} remaining={:.2} pinned={}",
            self.scroll.offset,
            self.scroll.target,
            max - self.scroll.offset,
            self.scroll.end_pinned
        );
    }

    /// Snap the scroll target (row-aligned) so `selected` is fully visible.
    pub(super) fn scroll_into_view(&mut self) {
        let sel_top = row_offset(self.launcher.selected, self.browse_separator());
        let sel_bottom = sel_top + ROW_H;
        let visible = result_viewport_height(self.scroll_view_height());
        let view_bottom = self.scroll.target + visible;
        if sel_top < self.scroll.target {
            self.scroll.target = sel_top;
        } else if sel_bottom > view_bottom {
            self.scroll.target = sel_bottom - visible;
        }
        let max = self.max_scroll_px();
        self.scroll.target = self.scroll.target.clamp(0.0, max);
        self.scroll.end_pinned = max > 0.0 && self.scroll.target >= max;
    }

    /// Whether a smooth scroll animation is in progress.
    pub(super) fn scrolling(&self) -> bool {
        (self.scroll.target - self.scroll.offset).abs() >= 0.4
    }

    /// Ease the scroll toward its target (called each frame while scrolling).
    pub(super) fn tick_scroll(&mut self) {
        if self.ui.is_none() {
            return;
        }
        let diff = self.scroll.target - self.scroll.offset;
        if diff.abs() < 0.4 {
            self.scroll.tick_at = None;
            if self.scroll.offset != self.scroll.target {
                self.scroll.offset = self.scroll.target;
                self.refresh_visual();
            }
            return;
        }
        let now = Instant::now();
        let dt = self.scroll.tick_at.replace(now).map_or(1.0 / 180.0, |t| {
            now.saturating_duration_since(t).as_secs_f32()
        });
        self.scroll.offset += diff * crate::animation::decay_step(0.22, 180.0, dt);
        let settled = (self.scroll.target - self.scroll.offset).abs() < 0.4;
        if settled {
            self.scroll.offset = self.scroll.target;
            self.scroll.tick_at = None;
        }
        self.refresh_visual();
        if settled && self.scroll.end_pinned {
            self.report_scroll("wheel-settled");
        }
    }

    // Use the identical visible height as Uniforms::new, including the
    // fractional height of the fixed canvas. Never use backing capacity.
    pub(super) fn scrollbar_paint_height(&self) -> Option<f32> {
        let ui = self.ui.as_ref()?;
        Some(
            ui.renderer
                .as_ref()
                .map_or(ui.surface_height as f32, |r| r.visible_panel_height()),
        )
    }

    /// Same logical geometry as the painted scrollbar. Hit region is wider
    /// than the visible 5px thumb, so it remains easy to grab.
    fn scrollbar_metrics(&self) -> Option<(f32, f32, f32, f32, f32)> {
        if self.launcher.collapsing
            || self.mode_chooser_active()
            || self.transition.close_anim.is_some()
            || self.max_scroll_px() <= 0.0
        {
            return None;
        }
        let h = self.scrollbar_paint_height()?;
        let track_top = if self
            .launcher
            .results
            .first()
            .is_some_and(|r| r.source == ResultSource::Calculator)
        {
            RESULTS_TOP + ROW_H + 12.0
        } else {
            RESULTS_TOP
        };
        let track_bottom = scrollbar_track_bottom(h);
        if track_bottom <= track_top {
            return None;
        }
        let max = self.max_scroll_px();
        let (thumb_top, thumb_h) = scrollbar_geometry(
            self.launcher.results.len(),
            h,
            track_top,
            self.scroll.offset,
            max,
            self.browse_separator(),
        );
        if thumb_h <= 0.0 || track_bottom - track_top <= thumb_h {
            return None;
        }
        Some((track_top, track_bottom, thumb_top, thumb_h, max))
    }

    pub(super) fn over_scrollbar(&self, x: f32, y: f32) -> bool {
        self.scrollbar_metrics()
            .is_some_and(|(top, bottom, _, _, _)| {
                (x - (self.config.surface_width as f32 - 8.0)).abs() <= 7.0
                    && y >= top
                    && y <= bottom.min(self.panel.height)
            })
    }

    /// Consume presses on the track before result activation. Grabbing the
    /// thumb preserves its pointer offset; a track click centers it there.
    pub(super) fn begin_scrollbar_drag(&mut self, x: f32, y: f32) -> bool {
        if !self.over_scrollbar(x, y) {
            return false;
        }
        let Some((_, _, top, height, _)) = self.scrollbar_metrics() else {
            return false;
        };
        let on_thumb = y >= top && y <= top + height;
        let anchor = if on_thumb { (y - top) / height } else { 0.5 };
        self.scroll.drag = Some(anchor);
        self.scroll.target = self.scroll.offset;
        self.scroll.tick_at = None;
        self.update_hovered_row(None);
        self.update_copy_hover(None);
        // A press on an existing thumb must not move the list. Only a
        // track click or actual drag motion changes its position.
        if !on_thumb {
            self.drag_scrollbar(y);
        }
        true
    }

    pub(super) fn drag_scrollbar(&mut self, y: f32) {
        let Some(anchor) = self.scroll.drag else {
            return;
        };
        let Some((top, bottom, _, height, max)) = self.scrollbar_metrics() else {
            self.scroll.drag = None;
            return;
        };
        let next = scrollbar_offset(y, anchor, top, bottom, height, max);
        self.scroll.end_pinned = max > 0.0 && next >= max;
        if next != self.scroll.offset {
            self.scroll.offset = next;
            self.scroll.target = next;
            self.refresh_visual();
        }
    }

    pub(super) fn update_scrollbar_hover(&mut self, pos: Option<(f32, f32)>) {
        let hover =
            pos.is_some_and(|(x, y)| self.scroll.drag.is_some() || self.over_scrollbar(x, y));
        if let Some(r) = self.ui.as_mut().and_then(|u| u.renderer.as_mut())
            && r.set_scrollbar_hover(hover)
        {
            self.dirty = true;
        }
    }
}
fn reconcile_scroll(px: f32, target: f32, max: f32, pinned: bool) -> (f32, f32) {
    let settled = (px - target).abs() < 0.4;
    if pinned {
        (if settled { max } else { px.clamp(0.0, max) }, max)
    } else {
        (px.clamp(0.0, max), target.clamp(0.0, max))
    }
}
fn result_viewport_height(panel_height: f32) -> f32 {
    (panel_height - RESULTS_TOP - RESULTS_END_PAD).max(0.0)
}
pub(super) fn result_scroll_limit(total: usize, panel_height: f32, section: Option<usize>) -> f32 {
    // Compact single-row panels have smaller end insets. A single
    // fully fitting row must not acquire a fake scrollbar.
    if total == 1 && panel_height >= RESULTS_TOP + ROW_H + INFO_END_PAD {
        return 0.0;
    }
    (row_offset(total, section) - result_viewport_height(panel_height)).max(0.0)
}

fn scrollbar_offset(y: f32, anchor: f32, top: f32, bottom: f32, thumb_h: f32, max: f32) -> f32 {
    let travel = bottom - top - thumb_h;
    if travel <= 0.0 || max <= 0.0 {
        return 0.0;
    }
    let pos = y - anchor.clamp(0.0, 1.0) * thumb_h - top;
    // The last few pointer pixels can represent a full row or more.
    // Reserve a small endpoint capture zone and map the rest monotonically.
    let snap = (ROW_H * 1.25 * travel / max)
        .clamp(3.0, 12.0)
        .min(travel * 0.1);
    if pos <= snap {
        return 0.0;
    }
    if pos >= travel - snap {
        return max;
    }
    (pos / travel).clamp(0.0, 1.0) * max
}

pub(super) fn scrollbar_geometry(
    total: usize,
    surface_height: f32,
    track_top: f32,
    scroll_px: f32,
    max_scroll: f32,
    section: Option<usize>,
) -> (f32, f32) {
    if total == 0 || max_scroll <= 0.0 {
        return (0.0, 0.0);
    }
    let track_h = scrollbar_track_bottom(surface_height) - track_top;
    if track_h <= 0.0 {
        return (0.0, 0.0);
    }
    let content = row_offset(total, section);
    let visible = (content - max_scroll).clamp(0.0, content);
    let thumb_h = (visible / content * track_h).max(24.0).min(track_h);
    let frac = if max_scroll > 0.0 {
        (scroll_px / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (track_top + frac * (track_h - thumb_h), thumb_h)
}

#[cfg(test)]
mod scrollbar_drag_tests {
    use super::*;
    use crate::app::{MAX_ROWS, SINGLE_RESULT_END_PAD};
    use crate::renderer::{SECTION_GAP, row_at};
    #[test]
    fn drag_maps_track_to_entire_scroll_range() {
        assert_eq!(scrollbar_offset(70.0, 0.5, 60.0, 460.0, 40.0, 1800.0), 0.0);
        assert_eq!(
            scrollbar_offset(260.0, 0.5, 60.0, 460.0, 40.0, 1800.0),
            900.0
        );
        assert_eq!(
            scrollbar_offset(470.0, 0.5, 60.0, 460.0, 40.0, 1800.0),
            1800.0
        );
        assert_eq!(scrollbar_offset(200.0, 0.5, 60.0, 100.0, 40.0, 1800.0), 0.0);
    }
    #[test]
    fn short_info_panel_does_not_scroll() {
        assert_eq!(
            result_scroll_limit(1, RESULTS_TOP + ROW_H + INFO_END_PAD, None),
            0.0
        );
        assert_eq!(
            result_scroll_limit(1, RESULTS_TOP + ROW_H + SINGLE_RESULT_END_PAD, None),
            0.0
        );
    }
    #[test]
    fn final_row_is_fully_visible_at_scroll_limit() {
        for total in [11, 25, 100, 1000] {
            for height in [260.0_f32, 450.0, 600.0, 607.0] {
                let max = result_scroll_limit(total, height, None);
                let last_bottom = RESULTS_TOP + total as f32 * ROW_H - max;
                assert!((last_bottom - (height - RESULTS_END_PAD)).abs() < 0.01);
                let (top, thumb) = scrollbar_geometry(total, height, RESULTS_TOP, max, max, None);
                assert!((top + thumb - (scrollbar_track_bottom(height))).abs() < 0.01);
                assert!(
                    (scrollbar_offset(
                        top + thumb * 0.5,
                        0.5,
                        RESULTS_TOP,
                        scrollbar_track_bottom(height),
                        thumb,
                        max
                    ) - max)
                        .abs()
                        < 0.01
                );
            }
        }
        assert_eq!(
            result_scroll_limit(10, RESULTS_TOP + 10.0 * ROW_H + RESULTS_END_PAD, None),
            0.0
        );
        assert!(result_scroll_limit(5, 260.0, None) > 0.0);
    }
    #[test]
    fn pinned_end_survives_visible_height_change() {
        let n = 150;
        let old = result_scroll_limit(n, 607.0, None);
        let new = result_scroll_limit(n, 570.0, None);
        assert_eq!(reconcile_scroll(old, old, new, true), (new, new));
        assert_eq!(
            reconcile_scroll(old - 100.0, old, new, true),
            (old - 100.0, new)
        );
        assert_eq!(reconcile_scroll(150.0, 150.0, new, false), (150.0, 150.0));
        assert_eq!(
            RESULTS_TOP + n as f32 * ROW_H - new,
            570.0 - RESULTS_END_PAD
        );
    }
    #[test]
    fn rounded_corner_endpoint_captures_last_row() {
        let panel = 607.0;
        let total = 150;
        let max = result_scroll_limit(total, panel, None);
        let bottom = scrollbar_track_bottom(panel);
        let (top, thumb) = scrollbar_geometry(total, panel, RESULTS_TOP, max, max, None);
        for anchor in [0.0_f32, 0.25, 0.5, 1.0] {
            let y = top + anchor * thumb - 2.5;
            assert_eq!(
                scrollbar_offset(y, anchor, RESULTS_TOP, bottom, thumb, max),
                max
            );
        }
        let last_bottom = RESULTS_TOP + total as f32 * ROW_H - max;
        assert!((last_bottom - (panel - RESULTS_END_PAD)).abs() < 0.001);
    }
    #[test]
    fn visible_endpoint_maps_to_last_row_at_fractional_heights() {
        for n in [12, 87, 1000] {
            for h in [260.2_f32, 450.5, 567.8, 607.0] {
                let max = result_scroll_limit(n, h, None);
                let bottom = scrollbar_track_bottom(h);
                let (top, thumb) = scrollbar_geometry(n, h, RESULTS_TOP, max, max, None);
                assert!((top + thumb - bottom).abs() < 0.001);
                for anchor in [0.0_f32, 0.5, 1.0] {
                    assert_eq!(
                        scrollbar_offset(
                            top + thumb * anchor,
                            anchor,
                            RESULTS_TOP,
                            bottom,
                            thumb,
                            max
                        ),
                        max
                    );
                    assert_eq!(
                        scrollbar_offset(bottom + 50.0, anchor, RESULTS_TOP, bottom, thumb, max),
                        max
                    );
                }
                assert!(
                    (RESULTS_TOP + n as f32 * ROW_H - max - (h - RESULTS_END_PAD)).abs() < 0.01
                );
            }
        }
    }
    #[test]
    fn separator_gap_is_not_clickable_and_last_row_remains_visible() {
        let section = Some(6);
        for i in 0..20 {
            assert_eq!(
                row_at(row_offset(i, section) + ROW_H * 0.5, section),
                Some(i)
            );
        }
        assert_eq!(row_at(6.0 * ROW_H + SECTION_GAP * 0.5, section), None);
        let h = 567.0;
        let max = result_scroll_limit(87, h, section);
        assert_eq!(max, result_scroll_limit(87, h, None) + SECTION_GAP);
        let (top, thumb) = scrollbar_geometry(87, h, RESULTS_TOP, max, max, section);
        assert!((top + thumb - scrollbar_track_bottom(h)).abs() < 0.001);
        assert!(
            (RESULTS_TOP + row_offset(87, section) - max - (h - RESULTS_END_PAD)).abs() < 0.001
        );
    }
    #[test]
    fn grabbing_thumb_does_not_jump() {
        let max = 1000.0;
        let scroll = 370.0;
        let (top, height) =
            scrollbar_geometry(MAX_ROWS + 20, 500.0, RESULTS_TOP, scroll, max, None);
        for anchor in [0.0_f32, 0.25, 0.5, 1.0] {
            let next = scrollbar_offset(
                top + anchor * height,
                anchor,
                RESULTS_TOP,
                scrollbar_track_bottom(500.0),
                height,
                max,
            );
            assert!((next - scroll).abs() < 0.001);
        }
    }
}
