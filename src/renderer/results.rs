//! Result content, selection, hover and scroll state.

use super::{
    COMPACT_FONT, IconCache, RESULT_FONT, RESULT_LEFT, RESULTS_TOP, ROW_H, Renderer, ResultRows,
    RowShapeKey, SECTION_GAP, mode_selector, pack_own_icon_tiles, reveal_alpha,
};
use glyphon::{Attrs, CustomGlyph, Family, Metrics, Shaping};

impl Renderer {
    /// Set the result rows: title, (possibly empty) subtitle, and optional icon
    /// name per row.
    pub fn set_results(&mut self, rows: ResultRows<'_>) {
        let ResultRows {
            titles,
            subtitles,
            icons,
            own_icon_tiles,
            compact,
            emphasize,
            selected,
        } = rows;
        let attrs = Attrs::new().family(Family::Name("Inter"));
        let base = if compact { COMPACT_FONT } else { RESULT_FONT };
        // Empty-state message (a single informational row) reads a bit large.
        let font = if emphasize { base * 1.15 } else { base };
        // Size the buffers to hold every row: tying height to the (still-growing)
        // panel would leave `shape_until_scroll` clipping the lower rows' text.
        let lw = self.context.logical.0 as f32;
        let bh = (titles.len() as f32 + 1.0) * ROW_H;
        let width = self.context.logical.0;
        let changed = !self.row_shape_key.as_ref().is_some_and(|key| {
            key.width == width
                && key.compact == compact
                && key.emphasize == emphasize
                && key.titles == titles
                && key.subtitles == subtitles
        });
        if changed {
            self.glyphs_dirty = true;
            self.buffers.results_buffer.set_size(Some(lw), Some(bh));
            self.buffers.subs_buffer.set_size(Some(lw), Some(bh));
            self.buffers
                .results_buffer
                .set_metrics(Metrics::new(font, ROW_H));
            // One physical line per row: long clipboard entries must not soft-wrap
            // onto a second line (they're clipped at the row's right edge instead).
            self.buffers
                .results_buffer
                .set_wrap(glyphon::cosmic_text::Wrap::None);
            self.buffers.results_buffer.set_text(
                &titles.join("\n"),
                &attrs.clone().weight(glyphon::cosmic_text::Weight::MEDIUM),
                Shaping::Advanced,
                None,
            );
            self.buffers
                .results_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.buffers
                .subs_buffer
                .set_wrap(glyphon::cosmic_text::Wrap::None);
            self.buffers.subs_buffer.set_text(
                &subtitles.join("\n"),
                &attrs,
                Shaping::Advanced,
                None,
            );
            self.buffers
                .subs_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.row_shape_key = Some(RowShapeKey {
                width,
                compact,
                emphasize,
                titles: titles.to_vec(),
                subtitles: subtitles.to_vec(),
            });
        }

        // Empty-state rows carry no icon tile — just the message at the left pad.
        self.results_left = if emphasize { 26.0 } else { RESULT_LEFT };
        self.row_count = if emphasize { 0.0 } else { titles.len() as f32 };
        self.n_rows = titles.len();
        let mask = pack_own_icon_tiles(own_icon_tiles);
        if self.own_icon_tiles != mask {
            self.own_icon_tiles = mask;
            self.write_uniforms();
            self.glyphs_dirty = true;
        }
        if self.selected != selected {
            self.glyphs_dirty = true;
        }
        self.selected = selected;
        if !self
            .icon_names_key
            .as_ref()
            .is_some_and(|(e, n)| *e == emphasize && n.as_slice() == icons)
        {
            self.icon_names_key = Some((emphasize, icons.to_vec()));
            self.glyphs_dirty = true;
            self.buffers.icon_glyphs.clear();
            self.icon_bases.clear();
            self.icon_rows.clear();
            for (i, icon) in icons.iter().enumerate().filter(|_| !emphasize) {
                let Some(name) = icon else { continue };
                let Some(base) = self.icon_id(name) else {
                    continue;
                };
                self.icon_bases.push(base);
                self.icon_rows.push(i);
                self.buffers.icon_glyphs.push(CustomGlyph {
                    id: 0,
                    left: 0.0,
                    top: 0.0,
                    width: 0.0,
                    height: 0.0,
                    color: None,
                    snap_to_physical_pixel: true,
                    metadata: 0,
                });
            }
        }
        self.update_row_glyphs();
    }

    pub(super) fn merge_content_alpha(&self) -> f32 {
        if self.mode_merging {
            mode_selector::merge_list_alpha(1.0 - self.mode_stretch)
        } else {
            1.0
        }
    }

    pub(super) fn row_alpha(&self, i: usize) -> f32 {
        reveal_alpha(self.reveal_t, i) * self.merge_content_alpha()
    }

    /// Advance the list stagger-reveal to time `t` (seconds since the list
    /// appeared; `REVEAL_IDLE` = fully revealed): recompose each row icon's
    /// faded glyph id and push the reveal time to the shader (tiles + selection).
    /// Text row alphas are applied at render time. Caller renders afterwards.
    pub fn apply_reveal(&mut self, t: f32) {
        if self.reveal_t == t {
            return;
        }
        self.glyphs_dirty = true;
        self.reveal_t = t;
        for k in 0..self.buffers.icon_glyphs.len() {
            let a = self.row_alpha(self.icon_rows[k]);
            self.buffers.icon_glyphs[k].id = IconCache::compose(self.icon_bases[k], a);
        }
        self.write_uniforms();
    }

    /// Set the selection-lift factor (0 = flat, 1 = full grow; may slightly
    /// overshoot). Feeds the tile grow (uniform), icon size, and hint slide.
    pub fn set_sel_grow(&mut self, g: f32) {
        if self.sel_grow == g {
            return;
        }
        self.glyphs_dirty = true;
        self.sel_grow = g;
        self.update_row_glyphs();
        self.write_uniforms();
    }

    /// Set the mouse-hover row highlight top (logical px, scroll-adjusted), or
    /// `None` to clear it.
    pub fn set_hover(&mut self, top: Option<f32>) {
        self.hover_top = top.unwrap_or(0.0);
        self.write_uniforms();
    }

    /// Calculator card downward growth (logical px) needed for the current
    /// answer, so the caller can size the panel to match.
    pub fn calc_grow(&self) -> f32 {
        self.calc_grow
    }

    /// Set whether the calculator copy button is hovered (brightens it).
    pub fn set_copy_hover(&mut self, hover: bool) {
        self.copy_hover = if hover { 1.0 } else { 0.0 };
        self.write_uniforms();
    }

    /// Set the browse-section separator line position (logical px), or `None`
    /// to hide it. Drawn as a thin rule like the search-row divider.
    pub(super) fn browse_separator(&self) -> Option<usize> {
        if self.separator_top > 0.0 && self.hide_bar_divider < 0.5 {
            Some(
                ((self.separator_top - RESULTS_TOP - SECTION_GAP * 0.5) / ROW_H)
                    .round()
                    .max(0.0) as usize,
            )
        } else {
            None
        }
    }

    pub fn set_separator(&mut self, top: Option<f32>, hide_bar_divider: bool) {
        let old = self.browse_separator();
        self.separator_top = top.unwrap_or(0.0);
        let next = if hide_bar_divider { 1.0 } else { 0.0 };
        if self.hide_bar_divider != next {
            self.glyphs_dirty = true;
        }
        self.hide_bar_divider = next;
        if old != self.browse_separator() {
            self.glyphs_dirty = true;
            self.update_row_glyphs();
        }
        self.write_uniforms();
    }

    /// Set the open-flourish uniforms: sub-pixel content scale per axis and the
    /// opacity fade (all 1.0 = neutral). Writing is enough; the next `render()`
    /// picks them up.
    pub fn set_transition(&mut self, pose: [f32; 4]) {
        self.transition_pose = pose;
    }

    pub(crate) fn visible_panel_height(&self) -> f32 {
        self.visual_height.unwrap_or(self.context.logical.1 as f32)
    }

    /// Set the smooth-scroll offset (logical px the results are shifted up by).
    pub fn set_scroll_offset(&mut self, px: f32) {
        if self.scroll_offset == px {
            return;
        }
        self.glyphs_dirty = true;
        self.scroll_offset = px;
        self.update_row_glyphs();
        self.write_uniforms();
    }

    /// Set the caret opacity (0..1) for the smooth blink.
    pub fn set_caret_alpha(&mut self, alpha: f32) {
        self.caret_alpha = alpha;
        self.write_uniforms();
    }

    /// Set the scrollbar thumb geometry (logical px); height <= 0 hides it.
    pub fn set_scrollbar(&mut self, top: f32, height: f32, track_top: f32) {
        self.scrollbar_top = top;
        self.scrollbar_height = height;
        if height <= 0.0 {
            self.scrollbar_hover = false;
        }
        self.sb_track_top = track_top;
        self.write_uniforms();
    }

    /// Hover affects only the existing analytic thumb, never glyphs or layout.
    pub fn set_scrollbar_hover(&mut self, hover: bool) -> bool {
        let hover = hover && self.scrollbar_height > 0.0;
        if self.scrollbar_hover == hover {
            return false;
        }
        self.scrollbar_hover = hover;
        self.write_uniforms();
        true
    }

    /// Set the highlighted row's top edge (logical px, already scroll-adjusted
    /// by the caller), or clear the highlight with `None`.
    pub fn set_selection(&mut self, sel_top: Option<f32>) {
        match sel_top {
            Some(top) => {
                self.sel_top = top;
                self.sel_height = ROW_H;
            }
            None => self.sel_height = 0.0,
        }
        self.write_uniforms();
    }
}
