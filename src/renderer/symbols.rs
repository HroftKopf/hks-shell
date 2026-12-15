//! Mode symbols and the retained result icon batch.

use super::theme::Palette;
use super::{
    ICON_INNER, ICON_LEFT, ICON_SIZE, IconCache, MODE_ICONS, RESULTS_TOP, ROW_H, Renderer,
    mode_selector, own_icon_tile, row_offset,
};
use glyphon::CustomGlyph;

impl Renderer {
    /// Retained icon batch: blurred icons come into focus as droplets settle.
    pub(super) fn rebuild_mode_glyphs(&mut self) {
        self.buffers.mode_glyphs.clear();
        // Header only: draw outgoing/incoming symbols together. The
        // magnifier remains analytic in WGSL, driven by weight zero.
        for (index, &name) in MODE_ICONS.iter().enumerate() {
            let weight = self.scope_icon_blend.weights[index + 1].clamp(0.0, 1.0);
            let alpha = weight * self.presentation.opacity;
            if alpha <= 0.0 {
                continue;
            }
            let Some(base) = self.icon_id(name) else {
                continue;
            };
            let level = ((1.0 - weight) * mode_selector::BLUR_LEVELS as f32).round() as u8;
            let blurred = if level > 0 {
                self.icon_cache.borrow_mut().mode_blur_id(base, level)
            } else {
                None
            };
            // Existing blur assets have transparent padding. Keep the
            // inner symbol at 25.3 logical px, with a fixed center.
            let size = if blurred.is_some() {
                25.3 * 4.0 / 3.0
            } else {
                25.3
            };
            self.buffers.mode_glyphs.push(CustomGlyph {
                id: IconCache::compose(blurred.unwrap_or(base), alpha),
                left: 28.0 - size * 0.5,
                top: 26.0 - size * 0.5,
                width: size,
                height: size,
                color: Some(Palette::color(self.params.palette.symbol, 255)),
                snap_to_physical_pixel: true,
                metadata: 0,
            });
        }
        // Detached symbols are drawn by ModeSymbols with fractional GPU quads.
    }

    pub(super) fn update_row_glyphs(&mut self) {
        for k in 0..self.buffers.icon_glyphs.len() {
            let i = self.icon_rows[k];
            let size = if own_icon_tile(&self.own_icon_tiles, i) {
                ICON_SIZE
            } else {
                ICON_INNER
            };
            let left = ICON_LEFT + ICON_SIZE * 0.5 - size * 0.5;
            let top = RESULTS_TOP + row_offset(i, self.browse_separator()) + ROW_H * 0.5
                - self.scroll_offset
                - size * 0.5;
            let id = IconCache::compose(self.icon_bases[k], self.row_alpha(i));
            let glyph = &mut self.buffers.icon_glyphs[k];
            if glyph.id != id
                || glyph.left != left
                || glyph.top != top
                || glyph.width != size
                || glyph.height != size
            {
                glyph.id = id;
                glyph.left = left;
                glyph.top = top;
                glyph.width = size;
                glyph.height = size;
                self.glyphs_dirty = true;
            }
        }
    }

    /// Get (resolving+decoding on first use) a stable custom-glyph id for an
    /// icon name; `None` if it can't be resolved. Backed by the shared cache.
    pub(super) fn icon_id(&mut self, name: &str) -> Option<u16> {
        self.icon_cache.borrow_mut().id(name)
    }

    // Hover only changes the tint of the detached mode symbol. Reuse
    // the same atlas entry; no rasterization or extra GPU pass.
    pub fn set_mode_hover(&mut self, hover: Option<usize>) -> bool {
        let hover = hover
            .filter(|&i| i < MODE_ICONS.len() && self.mode_stretch >= 1.0 && !self.mode_merging);
        if self.mode_hover == hover {
            return false;
        }
        self.mode_hover = hover;
        self.rebuild_mode_glyphs();
        self.glyphs_dirty = true;
        true
    }

    pub fn set_mode_highlight(&mut self, pos: f32, progress: f32, merging: bool) {
        let p = progress.clamp(0.0, 1.0);
        if self.mode_pos == pos && self.mode_stretch == p && self.mode_merging == merging {
            return;
        }
        if self.mode_pos != pos {
            self.scope_icon_blend
                .retarget(pos.round() as usize, std::time::Instant::now());
        }
        self.mode_pos = pos;
        let progress_changed = self.mode_stretch != p || self.mode_merging != merging;
        let update_rows = progress_changed && (self.mode_merging || merging);
        self.mode_stretch = p;
        self.mode_merging = merging;
        if p < 1.0 || merging {
            self.mode_hover = None;
        }
        self.glyphs_dirty = true;
        self.rebuild_mode_glyphs();
        if update_rows {
            self.update_row_glyphs();
        }
        if progress_changed {
            let raw = self.input_left / self.render_scale + self.caret_offset;
            self.input_scroll =
                (raw - self.mode_input_right(self.context.logical.0 as f32)).max(0.0);
            self.caret_base_x = raw - self.input_scroll;
        }
        self.write_uniforms();
    }

    pub(crate) fn scope_icon_animating(&self) -> bool {
        self.scope_icon_blend.animating()
    }

    pub(crate) fn tick_scope_icon(&mut self) -> bool {
        if !self.scope_icon_blend.tick(std::time::Instant::now()) {
            return false;
        }
        self.rebuild_mode_glyphs();
        self.glyphs_dirty = true;
        self.write_uniforms();
        true
    }
}
