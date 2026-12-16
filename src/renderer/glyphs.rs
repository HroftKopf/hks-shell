//! Build and clip header and result batches before encoding the frame.

use super::composition::{GlyphBatch, GlyphCommand};
use super::layers::{IconLayer, TextLayer};
use super::scale::LogicalPx;
use super::theme::Palette;
use super::{
    BAR_H, CALC_EXPR_FONT, CALC_LEFT, CHIP_TOP, GlyphBuffers, IconCache, NAME_DY, RESULTS_TOP,
    ROW_H, Renderer, TEXT_TOP, icons, mode_selector, reveal_alpha, row_gap_before,
};
use glyphon::{Color as TextColor, CustomGlyph, Resolution, TextBounds};

struct ResultClip {
    bounds: [i32; 4],
    bands: Vec<[i32; 4]>,
}

impl Renderer {
    pub(super) fn prepare_glyphs(
        &mut self,
        split_results: bool,
        result_alpha: f32,
    ) -> Option<Vec<[i32; 4]>> {
        let mut result_clip_bands = Vec::new();
        let glyphs = crate::perf::span(crate::perf::Stage::Glyphs);
        // During blur, prepare both batches and the matching contour each frame.
        if self.glyphs_dirty || split_results {
            self.text_atlas.trim();
            self.viewport.update(
                &self.queue,
                Resolution {
                    width: self.panel_px.0,
                    height: self.panel_px.1,
                },
            );

            let inline_hint = self.inline_hint_layout();
            let (copy, calculator) = self.calculator_icons(inline_hint);
            let icon_cache = self.icon_cache.borrow();
            let clip = self.result_clip();
            let mut header_areas = self
                .header_batch(&self.buffers, inline_hint, calculator.as_ref())
                .into_areas();
            let result_areas = self
                .result_batch(&self.buffers, clip.bounds, result_alpha, copy.as_ref())
                .into_areas_with_result_clip(clip.bounds[1], &clip.bands);
            if split_results {
                if let Err(error) = self.result_renderer.prepare_with_custom(
                    &self.device,
                    &self.queue,
                    &mut self.font_system,
                    &mut self.text_atlas,
                    &self.viewport,
                    result_areas,
                    &mut self.swash_cache,
                    |req| icon_cache.rasterize(req),
                )
                {
                    log::warn!("event=glyph_prepare_failed batch=results error={error:?}");
                    self.glyphs_dirty = true;
                    return None;
                }
                result_clip_bands = clip.bands;
            } else {
                header_areas.extend(result_areas);
            }
            if let Err(error) = self.text_renderer.prepare_with_custom(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.text_atlas,
                &self.viewport,
                header_areas,
                &mut self.swash_cache,
                |req| icon_cache.rasterize(req),
            )
            {
                log::warn!("event=glyph_prepare_failed batch=header error={error:?}");
                self.glyphs_dirty = true;
                return None;
            }
            self.glyphs_dirty = false;
        }
        drop(glyphs);

        Some(result_clip_bands)
    }

    fn calculator_icons(
        &mut self,
        inline_hint: [f32; 4],
    ) -> (Option<CustomGlyph>, Option<CustomGlyph>) {
        // Use the same embedded two-document SVG for the Clipboard scope and
        // copy actions. Position it at the shader's existing calculator button
        // center; keep the button background, hover and hit testing unchanged.
        let copy_glyph = if self.has_answer && self.hide_bar_divider > 0.5 {
            self.icon_id(icons::COPY_ICON).map(|base| {
                let size = 22.425;
                CustomGlyph {
                    id: IconCache::compose(base, self.presentation.opacity * self.row_alpha(0)),
                    left: self.context.logical.0 as f32 - 34.0 - size * 0.5,
                    top: RESULTS_TOP + 28.5 - self.scroll_offset - size * 0.5,
                    width: size,
                    height: size,
                    color: Some(Palette::color(self.params.palette.symbol, 255)),
                    snap_to_physical_pixel: true,
                    metadata: 0,
                }
            })
        } else {
            None
        };
        let calc_header_glyph = if inline_hint[2] > 0.5 {
            self.icon_id("filetype:calc").map(|base| {
                let size = 23.0;
                CustomGlyph {
                    id: IconCache::compose(base, self.presentation.opacity),
                    left: self.context.logical.0 as f32 - 29.0 - size * 0.5,
                    top: 27.0 - size * 0.5,
                    width: size,
                    height: size,
                    color: None,
                    snap_to_physical_pixel: true,
                    metadata: 0,
                }
            })
        } else {
            None
        };

        (copy_glyph, calc_header_glyph)
    }

    fn result_clip(&self) -> ResultClip {
        // Results reach the lower outline. Only the curved corner portion
        // needs additional raster clip bands; the rest is one rectangle.
        let ctx = self.context;
        let visible_h = self.visual_height.unwrap_or(ctx.logical.1 as f32);
        let sx = self.panel_px.0 as f32 / ctx.logical.0 as f32;
        let sy = if self.visual_height.is_some() {
            self.render_scale
        } else {
            self.panel_px.1 as f32 / ctx.logical.1 as f32
        };
        let rim = self.params.outline_width.max(0.0) + 0.25;
        let clip_bottom = ((visible_h - rim) * sy)
            .floor()
            .max(0.0)
            .min(self.panel_px.1 as f32) as i32;
        let clip_top = (((RESULTS_TOP - 1.0) * self.render_scale).ceil() as i32).min(clip_bottom);
        let clip_left = (12.0 * self.render_scale).ceil() as i32;
        let body_width = if self.mode_merging {
            mode_selector::merge_shape(ctx.logical.0 as f32, 1.0 - self.mode_stretch)[0]
        } else {
            ctx.logical.0 as f32
        };
        let clip_right = ((body_width * sx).floor() as i32 - clip_left).max(clip_left);
        let clip_bands = if self.merge_content_alpha() <= 0.0 {
            Vec::new()
        } else {
            self.curve.bottom_clip_bands(
                body_width,
                visible_h,
                self.params.radius,
                [sx, sy],
                rim,
                [clip_left, clip_top, clip_right, clip_bottom],
            )
        };

        ResultClip {
            bounds: [clip_left, clip_top, clip_right, clip_bottom],
            bands: clip_bands,
        }
    }
    fn fade_text(&self) -> impl Fn(TextColor) -> TextColor + use<> {
        // Spawn fade: scale every text alpha by the open-flourish
        // opacity (1.0 = solid). Colored icons fade via `compose`.
        let cf = self.presentation.opacity.clamp(0.0, 1.0);
        move |c| TextColor::rgba(c.r(), c.g(), c.b(), (c.a() as f32 * cf) as u8)
    }
    fn header_batch<'a>(
        &self,
        buffers: &'a GlyphBuffers,
        inline_hint: [f32; 4],
        calc_header_glyph: Option<&'a CustomGlyph>,
    ) -> GlyphBatch<'a> {
        let fade = self.fade_text();
        // These particular legacy text anchors were tuned in physical pixels
        // at scale 1.2. Preserve that approved layout, then scale proportionally.
        // Use nominal scale, not the height-dependent rounded raster ratio:
        // otherwise glyph cache sizes and baselines can change every animation frame.
        let ctx = self.context;
        let reference_px = |v: f32| LogicalPx::from_reference_raster(v).raster(ctx);
        let merge_input_right = self.mode_input_right(self.panel_px.0 as f32 / self.render_scale);
        // Input scroll + clip: the query text shifts left by
        // `input_scroll` when long and is clipped to the input area
        // (between the chip and the mode buttons) so it never runs
        // under the buttons. The caret follows via `caret_base_x`.
        let q_left = self.input_left - self.input_scroll * self.render_scale;
        let q_bounds_left = self.input_left as i32;
        let input_right = (merge_input_right * self.render_scale) as i32;
        let palette = self.params.palette;
        let mut areas = GlyphBatch::new();
        // Single clean search glyph layer.
        areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.text_buffer,
            left: q_left,
            top: reference_px(TEXT_TOP),
            scale: self.render_scale,
            bounds: TextBounds {
                left: q_bounds_left,
                top: 0,
                right: input_right,
                bottom: self.panel_px.1 as i32,
            },
            default_color: fade(self.text_color),
        }));
        // Inline `in:<dir>` completion, dim, right after the query.
        if inline_hint[1] > 0.0
            && self
                .ghost_shape_key
                .as_deref()
                .is_some_and(|s| !s.is_empty())
        {
            areas.push(GlyphCommand::Text(TextLayer {
                buffer: &buffers.ghost_buffer,
                left: q_left + self.query_line_w * self.render_scale,
                top: reference_px(TEXT_TOP),
                scale: self.render_scale,
                bounds: TextBounds {
                    left: q_bounds_left,
                    top: 0,
                    right: input_right,
                    bottom: self.panel_px.1 as i32,
                },
                default_color: fade(Palette::inline_plate_color(true)),
            }));
        }
        if inline_hint[1] > 0.0 && self.inline_hint_key.is_some() {
            areas.push(GlyphCommand::Text(TextLayer {
                buffer: &buffers.inline_hint_buffer,
                left: ((inline_hint[0] + inline_hint[3]) * self.render_scale).round(),
                top: (TEXT_TOP * self.render_scale).round(),
                scale: self.render_scale,
                bounds: TextBounds {
                    left: 0,
                    top: 0,
                    right: input_right,
                    bottom: (BAR_H * self.render_scale) as i32,
                },
                default_color: fade(Palette::inline_plate_color(self.inline_hint_calculator)),
            }));
        }
        if let Some(glyph) = calc_header_glyph {
            areas.push(GlyphCommand::Icon(IconLayer {
                buffer: &buffers.icon_anchor,
                left: 0.0,
                top: 0.0,
                scale: self.render_scale,
                bounds: TextBounds {
                    left: 0,
                    top: 0,
                    right: self.panel_px.0 as i32,
                    bottom: (BAR_H * self.render_scale) as i32,
                },
                default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                glyphs: std::slice::from_ref(glyph),
            }));
        }
        // Mode chip label (centered). Rendered twice with a small
        // horizontal offset to fake a heavier weight (only Inter-Bold
        // is bundled).
        areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.chip_buffer,
            left: self.chip_text_left + reference_px(0.7),
            top: reference_px(CHIP_TOP),
            scale: self.render_scale,
            bounds: TextBounds {
                left: 0,
                top: 0,
                right: self.panel_px.0 as i32,
                bottom: self.panel_px.1 as i32,
            },
            default_color: fade(Palette::color(palette.foreground, 255)),
        }));
        areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.chip_buffer,
            left: self.chip_text_left,
            top: reference_px(CHIP_TOP),
            scale: self.render_scale,
            bounds: TextBounds {
                left: 0,
                top: 0,
                right: self.panel_px.0 as i32,
                bottom: self.panel_px.1 as i32,
            },
            default_color: fade(Palette::color(palette.foreground, 255)),
        }));
        areas.push(GlyphCommand::Icon(IconLayer {
            buffer: &buffers.icon_anchor,
            left: 0.0,
            top: 0.0,
            scale: self.render_scale,
            bounds: TextBounds {
                left: 0,
                top: 0,
                right: self.panel_px.0 as i32,
                bottom: self.panel_px.1 as i32,
            },
            default_color: fade(TextColor::rgba(255, 255, 255, 255)),
            glyphs: &buffers.mode_glyphs,
        }));

        areas
    }
    fn result_batch<'a>(
        &self,
        buffers: &'a GlyphBuffers,
        [clip_left, clip_top, clip_right, clip_bottom]: [i32; 4],
        result_alpha: f32,
        copy_glyph: Option<&'a CustomGlyph>,
    ) -> GlyphBatch<'a> {
        let fade = self.fade_text();
        let ctx = self.context;
        let reference_px = |v: f32| LogicalPx::from_reference_raster(v).raster(ctx);
        let scroll_shift = self.scroll_offset * self.render_scale;
        let section = self.browse_separator();
        let merge_alpha = self.merge_content_alpha();
        let row_top = reference_px(RESULTS_TOP + NAME_DY) - scroll_shift;
        let row_adv = ROW_H * self.render_scale; // physical per-row advance
        // Each visible row gets its own fractional baseline
        // correction. Do not round the row pitch (cumulative
        // drift) or change logical hit-test/scroll geometry.
        let aligned_top = |i: usize| {
            let gap = row_gap_before(i, section) * self.render_scale;
            let y = row_top + i as f32 * row_adv + gap;
            row_top + gap + (y.round() - y)
        };
        let title_right = (self.panel_px.0 as f32 - 92.0 * self.render_scale) as i32;
        // Calculator answer/expression clip: stop before the copy
        // button on the card's right so big numbers don't overlap it,
        // and at the card's bottom edge so a low-sitting answer can't
        // poke out under the plate.
        let calc_right =
            (self.panel_px.0 as i32 - reference_px(64.0).round() as i32).min(clip_right);
        let calc_bottom =
            (((RESULTS_TOP + 55.5 + self.calc_grow) * self.render_scale) as i32).min(clip_bottom);
        // The answer sits below the (possibly wrapped) expression line.
        let calc_answer_top = RESULTS_TOP
            + 40.0
            + (self.expr_lines.saturating_sub(1)) as f32 * (CALC_EXPR_FONT + 3.0);
        let palette = self.params.palette;
        let mut result_areas = GlyphBatch::new();
        // Selected row's "↵ open": brightens (210→255) and slides up
        // to 2px right as the selection lift ramps in.
        result_areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.sel_hint_buffer,
            left: ((-25.0 + 2.0 * self.sel_grow) * self.render_scale).round(),
            top: aligned_top(self.selected),
            scale: self.render_scale,
            bounds: TextBounds {
                left: clip_left,
                top: clip_top,
                right: clip_right,
                bottom: clip_bottom,
            },
            default_color: Palette::color(
                palette.on_accent,
                ((210.0 + 45.0 * self.sel_grow.clamp(0.0, 1.0))
                    * (reveal_alpha(self.reveal_t, self.selected) * merge_alpha))
                    as u8,
            ),
        }));
        // Small "expr =" line above the answer (empty otherwise).
        result_areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.calc_expr_buffer,
            left: reference_px(CALC_LEFT),
            top: reference_px(RESULTS_TOP + 22.0),
            scale: self.render_scale,
            bounds: TextBounds {
                left: 0,
                top: clip_top,
                right: calc_right,
                bottom: calc_bottom,
            },
            default_color: fade(Palette::color(
                palette.secondary,
                (255.0 * result_alpha) as u8,
            )),
        }));
        // Big calculator answer over the first row (empty otherwise).
        result_areas.push(GlyphCommand::Text(TextLayer {
            buffer: &buffers.answer_buffer,
            left: reference_px(CALC_LEFT),
            top: reference_px(calc_answer_top),
            scale: self.render_scale,
            bounds: TextBounds {
                left: 0,
                top: clip_top,
                right: calc_right,
                bottom: calc_bottom,
            },
            default_color: fade(Palette::color(
                palette.foreground,
                (255.0 * result_alpha) as u8,
            )),
        }));
        // Copy glyph is part of the existing glyph batch.
        if let Some(glyph) = copy_glyph {
            result_areas.push(GlyphCommand::Icon(IconLayer {
                buffer: &buffers.icon_anchor,
                left: 0.0,
                top: 0.0,
                scale: self.render_scale,
                bounds: TextBounds {
                    left: clip_left,
                    top: clip_top,
                    right: clip_right,
                    bottom: clip_bottom,
                },
                default_color: fade(TextColor::rgba(255, 255, 255, 255)),
                glyphs: std::slice::from_ref(glyph),
            }));
        }
        // Row icons (custom glyphs), anchored at (0,0) so the glyph
        // positions set in set_results() are absolute; top-clipped.
        result_areas.push(GlyphCommand::Icon(IconLayer {
            buffer: &buffers.icon_anchor,
            left: 0.0,
            top: 0.0,
            scale: self.render_scale,
            bounds: TextBounds {
                left: clip_left,
                top: clip_top,
                right: clip_right,
                bottom: clip_bottom,
            },
            default_color: fade(TextColor::rgba(255, 255, 255, 255)),
            glyphs: &buffers.icon_glyphs,
        }));

        // Per-row title + hint areas, each faded by its own reveal
        // alpha so the list appears one row at a time. (Icons fade
        // via their glyph id; tiles + selection fade in the shader.)
        for i in 0..self.n_rows {
            let a = reveal_alpha(self.reveal_t, i) * merge_alpha;
            let band_start = RESULTS_TOP * self.render_scale - scroll_shift
                + i as f32 * row_adv
                + row_gap_before(i, section) * self.render_scale;
            let band_bot = ((band_start + row_adv).ceil() as i32).min(clip_bottom);
            let top = (band_start.floor() as i32).max(clip_top);
            let detailed = self
                .row_shape_key
                .as_ref()
                .and_then(|key| key.subtitles.get(i))
                .is_some_and(|s| !s.is_empty())
                && self.row_count > 0.0;
            if top >= band_bot {
                continue;
            }
            result_areas.push(GlyphCommand::Text(TextLayer {
                buffer: &buffers.results_buffer,
                left: reference_px(self.results_left).round(),
                top: aligned_top(i)
                    - if detailed {
                        (7.5 * self.render_scale).round()
                    } else {
                        0.0
                    },
                scale: self.render_scale,
                bounds: TextBounds {
                    left: clip_left,
                    top,
                    right: title_right.min(clip_right).max(clip_left),
                    bottom: band_bot,
                },
                default_color: Palette::color(
                    if i == self.selected && self.row_count > 0.0 && !(self.has_answer && i == 0) {
                        palette.on_accent
                    } else {
                        palette.foreground
                    },
                    (255.0 * a) as u8,
                ),
            }));
            if detailed {
                result_areas.push(GlyphCommand::Text(TextLayer {
                    buffer: &buffers.subs_buffer,
                    left: reference_px(self.results_left).round(),
                    top: aligned_top(i) + (9.0 * self.render_scale).round(),
                    scale: self.render_scale,
                    bounds: TextBounds {
                        left: clip_left,
                        top,
                        right: title_right.min(clip_right).max(clip_left),
                        bottom: band_bot,
                    },
                    default_color: Palette::color(
                        if i == self.selected {
                            palette.on_accent
                        } else {
                            palette.secondary
                        },
                        ((if i == self.selected { 255.0 } else { 245.0 }) * a) as u8,
                    ),
                }));
            }
            result_areas.push(GlyphCommand::Text(TextLayer {
                buffer: &buffers.hint_buffer,
                left: (-25.0 * self.render_scale).round(),
                top: aligned_top(i),
                scale: self.render_scale,
                bounds: TextBounds {
                    left: clip_left,
                    top,
                    right: clip_right,
                    bottom: band_bot,
                },
                default_color: Palette::color(
                    if i == self.selected && self.row_count > 0.0 && !(self.has_answer && i == 0) {
                        palette.on_accent
                    } else {
                        palette.secondary
                    },
                    (240.0 * a) as u8,
                ),
            }));
        }

        result_areas
    }
}
