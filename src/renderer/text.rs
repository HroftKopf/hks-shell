//! Persistent text buffers, shaping, cursor hit testing and calculator layout.

use super::theme::Palette;
use super::{
    ANSWER_FONT, BAR_H, CALC_EXPR_FONT, CHIP_FONT, CHIP_GAP, CHIP_LEFT, FONT_SIZE, GlyphBuffers,
    HINT_FONT, LINE_HEIGHT, RESULT_FONT, ROW_H, Renderer, SUB_FONT, mode_selector,
};
use glyphon::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};

impl GlyphBuffers {
    pub(super) fn new(font_system: &mut FontSystem, width: u32, height: u32) -> Self {
        let mut text_buffer = Buffer::new(font_system, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        text_buffer.set_size(Some(width as f32), Some(height as f32));
        // The search input stays on a single line — long queries scroll
        // horizontally (see set_text) instead of wrapping onto a second line.
        text_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        text_buffer.shape_until_scroll(font_system, false);
        let mut ghost_buffer = Buffer::new(font_system, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        ghost_buffer.set_size(Some(width as f32), Some(height as f32));
        ghost_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        ghost_buffer.shape_until_scroll(font_system, false);
        let mut results_buffer = Buffer::new(font_system, Metrics::new(RESULT_FONT, ROW_H));
        results_buffer.set_size(Some(width as f32), Some(height as f32));
        results_buffer.shape_until_scroll(font_system, false);
        let mut subs_buffer = Buffer::new(font_system, Metrics::new(SUB_FONT, ROW_H));
        subs_buffer.set_size(Some(width as f32), Some(height as f32));
        subs_buffer.shape_until_scroll(font_system, false);
        // Empty buffer at (0,0) that carries the icon custom-glyphs so their
        // positions are absolute (glyph coords are relative to the TextArea).
        let mut icon_anchor = Buffer::new(font_system, Metrics::new(RESULT_FONT, ROW_H));
        icon_anchor.set_size(Some(width as f32), Some(height as f32));
        let mut answer_buffer =
            Buffer::new(font_system, Metrics::new(ANSWER_FONT, ANSWER_FONT + 4.0));
        answer_buffer.set_size(Some(width as f32), Some(height as f32));
        let mut inline_hint_buffer = Buffer::new(font_system, Metrics::new(14.0, LINE_HEIGHT));
        inline_hint_buffer.set_size(Some(width as f32), Some(BAR_H));
        inline_hint_buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
        inline_hint_buffer.shape_until_scroll(font_system, false);
        let mut calc_expr_buffer = Buffer::new(
            font_system,
            Metrics::new(CALC_EXPR_FONT, CALC_EXPR_FONT + 3.0),
        );
        calc_expr_buffer.set_size(Some(width as f32), Some(height as f32));
        // A long expression wraps onto more lines; the answer below it moves down
        // and the card grows to fit (see set_calc_expr / recompute_calc_grow).
        calc_expr_buffer.set_wrap(glyphon::cosmic_text::Wrap::WordOrGlyph);
        calc_expr_buffer.shape_until_scroll(font_system, false);
        let mut chip_buffer = Buffer::new(font_system, Metrics::new(CHIP_FONT, LINE_HEIGHT));
        chip_buffer.set_size(Some(width as f32), Some(height as f32));
        chip_buffer.shape_until_scroll(font_system, false);
        let mut hint_buffer = Buffer::new(font_system, Metrics::new(HINT_FONT, ROW_H));
        hint_buffer.set_size(Some(width as f32), Some(height as f32));
        hint_buffer.shape_until_scroll(font_system, false);
        let mut sel_hint_buffer = Buffer::new(font_system, Metrics::new(HINT_FONT, ROW_H));
        sel_hint_buffer.set_size(Some(width as f32), Some(height as f32));
        sel_hint_buffer.shape_until_scroll(font_system, false);
        answer_buffer.shape_until_scroll(font_system, false);

        Self {
            text_buffer,
            ghost_buffer,
            results_buffer,
            subs_buffer,
            icon_anchor,
            mode_glyphs: Vec::new(),
            answer_buffer,
            inline_hint_buffer,
            calc_expr_buffer,
            chip_buffer,
            hint_buffer,
            sel_hint_buffer,
            icon_glyphs: Vec::new(),
        }
    }
}
impl Renderer {
    /// Set the search-bar text (the query, or a dimmer placeholder when empty)
    /// and the caret byte offset (`cursor`) within it.
    pub fn set_text(&mut self, text: &str, placeholder: bool, cursor: usize) {
        // Cursor/placeholder affect placement, even when the shape is unchanged.
        let previous = (
            self.text_color,
            self.input_scroll,
            self.query_line_w,
            self.caret_base_x,
        );
        self.text_color = Palette::color(
            if placeholder {
                self.params.palette.symbol
            } else {
                self.params.palette.foreground
            },
            255,
        );
        if self.input_shape_key.as_deref() != Some(text) {
            self.glyphs_dirty = true;
            self.buffers.text_buffer.set_text(
                text,
                &Attrs::new()
                    .family(Family::Name("Inter"))
                    .weight(glyphon::cosmic_text::Weight::MEDIUM),
                Shaping::Advanced,
                None,
            );
            self.buffers
                .text_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.input_shape_key = Some(text.to_owned());
        }

        // glyphon treats TextArea.left as PHYSICAL px (it doesn't scale `left`),
        // so the text sits at TEXT_LEFT / self.render_scale in the shader's logical
        // space. Match the caret to that, otherwise it drifts right by the scale.
        let left = self.input_left / self.render_scale;
        let line_w = || {
            self.buffers
                .text_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        };
        let raw_caret = if placeholder {
            left - 0.9
        } else {
            let x = self
                .buffers
                .text_buffer
                .cursor_position(&glyphon::cosmic_text::Cursor::new(0, cursor))
                .map_or_else(&line_w, |(x, _)| x);
            left + x + if cursor >= text.len() { 0.9 } else { -0.9 }
        };
        // Horizontal scroll: when the caret would run under the mode buttons on
        // the right, shift the whole input left so the caret/tail stays visible.
        let bar_w = self.context.logical.0 as f32;
        let avail_right = self.mode_input_right(bar_w);
        self.input_scroll = (raw_caret - avail_right).max(0.0);
        // Caret offset is measured unshifted (so set_chip can re-derive it as the
        // chip animates); the scroll is applied on top.
        self.caret_offset = raw_caret - left;
        self.caret_base_x = raw_caret - self.input_scroll;
        // Where the inline ghost completion begins (end of the query text).
        self.query_line_w = if placeholder { 0.0 } else { line_w() };
        if previous
            != (
                self.text_color,
                self.input_scroll,
                self.query_line_w,
                self.caret_base_x,
            )
        {
            self.glyphs_dirty = true;
            self.write_uniforms();
        }
    }

    fn query_x(&self, pos: usize) -> f32 {
        self.buffers
            .text_buffer
            .cursor_position(&glyphon::cosmic_text::Cursor::new(0, pos))
            .map_or(self.query_line_w, |(x, _)| x)
    }

    pub(crate) fn query_hit(&self, x: f32, y: f32) -> bool {
        (0.0..BAR_H).contains(&y)
            && x >= self.input_left / self.render_scale
            && x <= self.mode_input_right(self.context.logical.0 as f32)
    }

    pub(crate) fn query_byte_at(&self, x: f32, text: &str) -> usize {
        let x = x - self.input_left / self.render_scale + self.input_scroll;
        if text.is_empty() {
            return 0;
        }
        let y = self
            .buffers
            .text_buffer
            .layout_runs()
            .next()
            .map_or(0.0, |run| run.line_top + run.line_height * 0.5);
        self.buffers
            .text_buffer
            .hit(x, y)
            .map_or(text.len(), |cursor| cursor.index.min(text.len()))
    }

    pub(crate) fn set_query_selection(&mut self, selection: Option<std::ops::Range<usize>>) {
        if self.query_selection != selection {
            self.query_selection = selection;
            self.write_uniforms();
        }
    }

    pub(super) fn query_selection_edges(&self) -> [f32; 4] {
        let Some(range) = &self.query_selection else {
            return [0.0; 4];
        };
        let left = self.input_left / self.render_scale;
        let right = self
            .mode_input_right(self.context.logical.0 as f32)
            .max(left);
        let offset = left - self.input_scroll;
        let a = (offset + self.query_x(range.start)).clamp(left, right);
        let b = (offset + self.query_x(range.end)).clamp(left, right);
        [a.min(b), a.max(b), 0.0, 0.0]
    }

    /// Set the inline `in:<dir>` completion shown dim after the query (empty
    /// string clears it). Positioned in `render` at the end of the query text.
    pub fn set_ghost(&mut self, tail: &str) {
        if self.ghost_shape_key.as_deref() == Some(tail) {
            return;
        }
        self.ghost_shape_key = Some(tail.to_owned());
        self.glyphs_dirty = true;
        self.buffers.ghost_buffer.set_text(
            tail,
            &Attrs::new()
                .family(Family::Name("Inter"))
                .weight(glyphon::cosmic_text::Weight::MEDIUM),
            Shaping::Advanced,
            None,
        );
        self.buffers
            .ghost_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.write_uniforms();
    }

    /// Set the mode chip: `label` (scope name) + its fixed `width` (logical px).
    /// Derives the centered chip-text position and the input's left edge.
    pub fn set_chip(&mut self, label: &str, width: f32) {
        if self.chip_width != width {
            self.glyphs_dirty = true;
        }
        if self.chip_shape_key.as_deref() != Some(label) {
            self.glyphs_dirty = true;
            self.buffers.chip_buffer.set_text(
                label,
                &Attrs::new().family(Family::Name("Inter")),
                Shaping::Advanced,
                None,
            );
            self.buffers
                .chip_buffer
                .shape_until_scroll(&mut self.font_system, false);
            self.chip_shape_key = Some(label.to_owned());
        }
        let text_w = self
            .buffers
            .chip_buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max);
        self.chip_width = width;
        // glyphon TextArea.left is physical; the shader pill is logical — so
        // positions here are `logical * self.render_scale`.
        self.chip_text_left = (CHIP_LEFT + (width - text_w) * 0.5) * self.render_scale;
        self.input_left =
            (CHIP_LEFT + if width > 0.0 { width + CHIP_GAP } else { 0.0 }) * self.render_scale;
        // Keep the caret glued to the (moving) input left edge, minus any scroll.
        self.caret_base_x =
            self.input_left / self.render_scale + self.caret_offset - self.input_scroll;
        self.write_uniforms();
    }

    /// Set the right-aligned per-row hints (one line per visible row). `hints`
    /// are the dim kind-labels (selected row blank); `sel_hints` carry only the
    /// selected row's "↵ open" (all other lines blank) in a parallel buffer.
    pub fn set_hints(&mut self, hints: &[String], sel_hints: &[String]) {
        let attrs = Attrs::new().family(Family::Name("Inter"));
        let align = Some(glyphon::cosmic_text::Align::Right);
        // Size to fit every row (see set_results); otherwise the lower rows'
        // hints get clipped by the buffer height while the panel is short.
        let lw = self.context.logical.0 as f32;
        let bh = (hints.len() as f32 + 1.0) * ROW_H;
        let width = self.context.logical.0;
        if self.hint_shape_key.as_ref().is_some_and(|(w, h, s)| {
            *w == width && h.as_slice() == hints && s.as_slice() == sel_hints
        }) {
            return;
        }
        self.glyphs_dirty = true;
        self.buffers.hint_buffer.set_size(Some(lw), Some(bh));
        self.buffers.sel_hint_buffer.set_size(Some(lw), Some(bh));
        self.buffers
            .hint_buffer
            .set_text(&hints.join("\n"), &attrs, Shaping::Advanced, align);
        self.buffers
            .hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.buffers.sel_hint_buffer.set_text(
            &sel_hints.join("\n"),
            &attrs,
            Shaping::Advanced,
            align,
        );
        self.buffers
            .sel_hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.hint_shape_key = Some((width, hints.to_vec(), sel_hints.to_vec()));
    }

    /// Shared inline assistant: formatted display text only. Acceptance and
    /// activation remain in the app, never in the paint layer.
    pub fn set_inline_hint(&mut self, hint: Option<&str>, calculator: bool) {
        if self.inline_hint_key.as_deref() == hint && self.inline_hint_calculator == calculator {
            return;
        }
        self.inline_hint_key = hint.map(str::to_owned);
        self.inline_hint_calculator = calculator;
        self.buffers.inline_hint_buffer.set_text(
            hint.unwrap_or(""),
            &Attrs::new()
                .family(Family::Name("Inter"))
                .weight(glyphon::cosmic_text::Weight::MEDIUM),
            Shaping::Advanced,
            None,
        );
        self.buffers
            .inline_hint_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.glyphs_dirty = true;
        self.write_uniforms();
    }

    // x, width, header calculator icon visible, action text offset.
    pub(super) fn inline_hint_layout(&self) -> [f32; 4] {
        let has_tail = self
            .ghost_shape_key
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        let has_action = self
            .inline_hint_key
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        if (!has_tail && !has_action) || self.mode_stretch > 0.001 || self.query_line_w <= 0.0 {
            return [0.0; 4];
        }
        let end = self.input_left / self.render_scale - self.input_scroll + self.query_line_w;
        let width = self.context.logical.0 as f32;
        let icon = if self.inline_hint_calculator && end < width - 58.0 {
            1.0
        } else {
            0.0
        };
        let tail_w = if has_tail {
            self.buffers
                .ghost_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        let action_w = if has_action {
            self.buffers
                .inline_hint_buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };
        // The text joins the typed query with zero gap; the white plate
        // begins 2px before the join, covering only the completion area.
        let x = if has_tail { end - 2.0 } else { end + 4.0 };
        let action_offset = if has_tail { 2.0 + tail_w + 7.0 } else { 5.0 };
        let pill_w = if has_action {
            action_offset + action_w + 5.0
        } else {
            2.0 + tail_w + 5.0
        };
        let right = if icon > 0.0 {
            width - 54.0
        } else {
            mode_selector::input_right(width, self.mode_stretch)
        };
        if x + pill_w > right || x < self.input_left / self.render_scale || tail_w + action_w <= 0.0
        {
            return [0.0, 0.0, icon, 0.0];
        }
        [x, pill_w, icon, action_offset]
    }

    /// Set the big calculator answer drawn over the first result row (`None`
    /// clears it, restoring the normal row title).
    pub fn set_answer(&mut self, text: Option<&str>) {
        let width = self.context.logical.0;
        if self
            .answer_shape_key
            .as_ref()
            .is_some_and(|(w, s)| *w == width && s.as_deref() == text)
        {
            return;
        }
        self.answer_shape_key = Some((width, text.map(str::to_owned)));
        self.glyphs_dirty = true;
        self.has_answer = text.is_some();
        // Wrap a very long number so the card grows downward instead of clipping
        // it. Wrap width = the answer area (left pad → before the copy button),
        // in buffer units (rendered at self.render_scale); matches the render clip.
        let wrap_w = (self.context.logical.0 as f32 - 98.0).max(1.0);
        self.buffers
            .answer_buffer
            .set_size(Some(wrap_w), Some(160.0));
        self.buffers
            .answer_buffer
            .set_wrap(glyphon::cosmic_text::Wrap::Glyph);
        self.buffers.answer_buffer.set_text(
            text.unwrap_or(""),
            &Attrs::new().family(Family::Name("Inter")),
            Shaping::Advanced,
            None,
        );
        self.buffers
            .answer_buffer
            .shape_until_scroll(&mut self.font_system, false);
        // Measure the wrapped line count → how much taller the card must be.
        self.answer_lines = self.buffers.answer_buffer.layout_runs().count().max(1);
        self.recompute_calc_grow();
    }

    /// Recompute the calculator card's downward growth from the wrapped line
    /// counts of the expression and the answer, and push it to the shader.
    /// Extra expression lines and extra answer lines each add their line height,
    /// plus a little bottom slack so the answer isn't clipped.
    fn recompute_calc_grow(&mut self) {
        self.calc_grow = if self.has_answer {
            (self.expr_lines.saturating_sub(1)) as f32 * (CALC_EXPR_FONT + 3.0)
                + (self.answer_lines.saturating_sub(1)) as f32 * (ANSWER_FONT + 4.0)
                + 1.0
        } else {
            0.0
        };
        self.write_uniforms();
    }

    /// Set the small "expr =" line drawn above the big calculator answer
    /// (`None` clears it).
    pub fn set_calc_expr(&mut self, text: Option<&str>) {
        let width = self.context.logical.0;
        if self
            .expr_shape_key
            .as_ref()
            .is_some_and(|(w, s)| *w == width && s.as_deref() == text)
        {
            return;
        }
        self.expr_shape_key = Some((width, text.map(str::to_owned)));
        self.glyphs_dirty = true;
        self.has_calc_expr = text.is_some();
        // Wrap at the same width as the answer (left pad → before the copy
        // button) so a long expression flows onto more lines instead of clipping.
        let wrap_w = (self.context.logical.0 as f32 - 98.0).max(1.0);
        self.buffers
            .calc_expr_buffer
            .set_size(Some(wrap_w), Some(160.0));
        self.buffers.calc_expr_buffer.set_text(
            text.unwrap_or(""),
            &Attrs::new().family(Family::Name("Inter")),
            Shaping::Advanced,
            None,
        );
        self.buffers
            .calc_expr_buffer
            .shape_until_scroll(&mut self.font_system, false);
        self.expr_lines = self.buffers.calc_expr_buffer.layout_runs().count().max(1);
        self.recompute_calc_grow();
    }

    /// Set the mode highlight: `pos` is the fractional segment index (animated),
    /// `stretch` is the horizontal stretch in px (0 = circle).
    pub(super) fn mode_input_right(&self, w: f32) -> f32 {
        if self.mode_merging {
            mode_selector::merge_shape(w, 1.0 - self.mode_stretch)[0] - 10.0
        } else {
            mode_selector::input_right(w, self.mode_stretch)
        }
    }
}
