//! Encode and submit the ordered launcher passes.

use super::composition::{LAUNCHER_PASSES, PassKind, RasterPlacement, begin_color_pass};
use super::{Renderer, composition, mode_symbols, scale};

impl Renderer {
    pub(super) fn draw_to(&mut self, view: wgpu::TextureView) -> bool {
        {
            let _uniforms = crate::perf::span(crate::perf::Stage::Uniforms);
            self.flush_uniforms();
        }

        let source_view = self.root_effect.prepare(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            self.transition_pose,
        );

        let result_alpha = self.row_alpha(0);
        let result_blur = if result_alpha > 0.0 && result_alpha < 1.0 {
            3.0 * (1.0 - result_alpha)
        } else {
            0.0
        };
        let result_view = self.result_effect.prepare(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            [1.0, 1.0, 1.0, result_blur],
        );
        let Some(result_clip_bands) = self.prepare_glyphs(result_view.is_some(), result_alpha)
        else {
            return false;
        };
        let encode = crate::perf::span(crate::perf::Stage::Encode);
        let draw_mode_symbols = self.mode_symbols.prepare(
            &self.queue,
            self.context,
            mode_symbols::ModePaint {
                stretch: self.mode_stretch,
                merging: self.mode_merging,
                selected: self.mode_pos,
                hover: self.mode_hover,
                symbol: self.params.palette.symbol,
                opacity: self.presentation.opacity,
            },
        );

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("glass encoder"),
            });

        let gpu_slot = self
            .gpu_profile
            .as_mut()
            .filter(|_| self.surface.is_some())
            .and_then(|p| p.begin(source_view.is_some()));
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            p.stamp(&mut encoder, i, 0);
        }
        {
            let mut pass = begin_color_pass(
                &mut encoder,
                source_view.as_ref().unwrap_or(&view),
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                "glass pass",
            );
            // The analytic launcher shader is still a single background command.
            // Keep glyphs batched above it in the same render pass.
            let placement = RasterPlacement::panel(self.panel_px, self.pad_px);
            for kind in LAUNCHER_PASSES {
                match kind {
                    PassKind::Analytic => {
                        if let Some(h) = self.visual_height {
                            let bottom = scale::canvas_paint_height(
                                h,
                                self.render_scale,
                                self.pad_px,
                                self.config.height,
                            );
                            pass.set_scissor_rect(0, 0, self.config.width, bottom);
                        }
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, &self.bind_group, &[]);
                        pass.draw(0..3, 0..1);
                    }
                    PassKind::Glyphs => {
                        placement.apply(&mut pass);
                        if let Err(error) =
                            self.text_renderer
                                .render(&self.text_atlas, &self.viewport, &mut pass)
                        {
                            log::warn!("event=glyph_render_failed batch=header error={error:?}");
                            self.glyphs_dirty = true;
                            return false;
                        }
                        if draw_mode_symbols {
                            self.mode_symbols.draw(&mut pass);
                        }
                    }
                }
            }
        }

        if let Some(result_view) = result_view.as_ref() {
            {
                let mut pass = begin_color_pass(
                    &mut encoder,
                    result_view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    "result glyph isolation",
                );
                RasterPlacement::panel(self.panel_px, self.pad_px).apply(&mut pass);
                if let Err(error) =
                    self.result_renderer
                        .render(&self.text_atlas, &self.viewport, &mut pass)
                {
                    log::warn!("event=glyph_render_failed batch=results error={error:?}");
                    self.glyphs_dirty = true;
                    return false;
                }
            }
            self.result_effect.encode_overlay(
                composition::CompositeTarget {
                    queue: &self.queue,
                    encoder: &mut encoder,
                    destination: source_view.as_ref().unwrap_or(&view),
                    scale: self.render_scale,
                    size: (self.config.width, self.config.height),
                },
                result_blur,
                self.pad_px,
                &result_clip_bands,
            );
        }
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            p.stamp(&mut encoder, i, 1);
        }
        if source_view.is_some() {
            if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
                p.stamp(&mut encoder, i, 2);
            }
            let center_y = self.pad_px as f32
                + self
                    .visual_height
                    .map(|h| h * self.render_scale)
                    .unwrap_or(self.panel_px.1 as f32)
                    * 0.5;
            let paint_bottom = self.visual_height.map(|h| {
                scale::canvas_paint_height(h, self.render_scale, self.pad_px, self.config.height)
            });
            self.root_effect.encode(
                composition::CompositeTarget {
                    queue: &self.queue,
                    encoder: &mut encoder,
                    destination: &view,
                    scale: self.render_scale,
                    size: (self.config.width, self.config.height),
                },
                self.transition_pose,
                [self.config.width as f32 * 0.5, center_y],
                paint_bottom,
            );
        }
        if let (Some(p), Some(i)) = (&self.gpu_profile, gpu_slot) {
            if source_view.is_some() {
                p.stamp(&mut encoder, i, 3);
            }
            p.resolve(&mut encoder, i);
        }
        let commands = encoder.finish();
        drop(encode);
        {
            let _submit = crate::perf::span(crate::perf::Stage::Submit);
            self.queue.submit(Some(commands));
        }
        if let (Some(p), Some(i)) = (&mut self.gpu_profile, gpu_slot) {
            p.submitted(i);
        }
        true
    }
}
