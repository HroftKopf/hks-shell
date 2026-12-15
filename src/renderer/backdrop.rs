//! Panel geometry, pointer transforms and compositor blur regions.

use super::theme::Palette;
use super::{BAR_H, GlassParams, Renderer, mode_selector, scale};

impl Renderer {
    pub(super) fn rebuild_panel_curve(&mut self) {
        self.curve = self.curve_cache.get(
            self.params.corner_transition,
            self.params.radius,
            self.visual_height.unwrap_or(self.context.logical.1 as f32),
        );
    }

    /// The viewport may change without a buffer resize (intro animation).
    /// Update the shadow uniforms before presenting the matching frame.
    pub fn set_surface_destination(&mut self, destination: (i32, i32)) {
        if self.destination != Some(destination) {
            self.destination = Some(destination);
            self.write_uniforms();
        }
    }

    /// Replace the glass appearance and redraw (used by config live-reload).
    pub fn set_glass_params(&mut self, params: GlassParams) {
        let from = [self.params.corner_transition, self.params.radius];
        let target = [params.corner_transition, params.radius];
        let placeholder = self.text_color == Palette::color(self.params.palette.symbol, 255);
        self.params = params;
        self.text_color = Palette::color(
            if placeholder {
                params.palette.symbol
            } else {
                params.palette.foreground
            },
            255,
        );
        self.glyphs_dirty = true;
        self.rebuild_mode_glyphs();
        if self.continuous
            && from != target
            && target.iter().all(|v| v.is_finite())
            && from.iter().all(|v| v.is_finite())
        {
            self.params.corner_transition = from[0];
            self.params.radius = from[1];
            self.geometry_tween = Some((std::time::Instant::now(), from, target));
        } else {
            self.geometry_tween = None;
            self.rebuild_panel_curve();
        }
        self.write_uniforms();
    }

    pub fn geometry_animating(&self) -> bool {
        self.geometry_tween.is_some()
    }

    /// Advance radius and smoothing together; the same frame's blur region is
    /// derived from these exact uniforms. Both radius and smoothing affect
    /// the length of the vertical-side curvature ramp.
    pub fn tick_geometry(&mut self) -> bool {
        let Some((start, from, to)) = self.geometry_tween else {
            return false;
        };
        let t = (start.elapsed().as_secs_f32() / 0.18).clamp(0.0, 1.0);
        let e = t * t * (3.0 - 2.0 * t);
        let smooth = if t >= 1.0 {
            to[0]
        } else {
            from[0] + (to[0] - from[0]) * e
        };
        let radius = if t >= 1.0 {
            to[1]
        } else {
            from[1] + (to[1] - from[1]) * e
        };
        if self.params.corner_transition != smooth || self.params.radius != radius {
            self.params.corner_transition = smooth;
            self.params.radius = radius;
            self.rebuild_panel_curve();
        }
        if t >= 1.0 {
            self.geometry_tween = None;
        }
        self.write_uniforms();
        true
    }

    /// Map Wayland surface coordinates back into the unpadded panel space.
    pub fn panel_position(&self, x: f64, y: f64, dest: (i32, i32)) -> (f32, f32) {
        if self.canvas_height.is_some() {
            let h = self.visual_height.unwrap_or(self.context.logical.1 as f32);
            let center = [
                self.config.width as f32 * 0.5,
                self.pad_px as f32 + h * self.render_scale * 0.5,
            ];
            let [px, py] = scale::inverse_root(
                [x as f32, y as f32],
                dest,
                (self.config.width, self.config.height),
                center,
                self.transition_pose,
            );
            let sx = self.context.raster_scale()[0];
            let cx = self.context.logical.0 as f32 * 0.5;
            return (
                cx + ((px - self.pad_px as f32) / sx - cx) / self.presentation.scale[0].max(0.001),
                (py - self.pad_px as f32)
                    / self.render_scale
                    / self.presentation.scale[1].max(0.001),
            );
        }
        let [x, y] = self.context.surface_to_logical(
            [x as f32, y as f32],
            dest,
            self.pad_px,
            [self.presentation.scale[0], self.presentation.scale[1]],
        );
        (x, y)
    }

    /// Skip rebuilding the region during caret, scrolling and text-only redraws.
    pub fn blur_geometry_key(&self, destination: (i32, i32)) -> [u32; 10] {
        [
            self.context.logical.0,
            self.visual_height
                .map(f32::to_bits)
                .unwrap_or(self.context.logical.1),
            destination.0 as u32,
            destination.1 as u32,
            self.render_scale.to_bits(),
            self.transition_pose[0].to_bits(),
            self.transition_pose[1].to_bits(),
            self.params.radius.to_bits(),
            self.params.corner_transition.to_bits(),
            self.mode_stretch.to_bits() ^ (if self.mode_merging { 0x80000000 } else { 0 }),
        ]
    }

    /// Region is computed from the actual buffer geometry and viewport, not a
    /// second approximation of the requested design dimensions.
    pub fn blur_region(&self, destination: (i32, i32)) -> Vec<[i32; 4]> {
        let w = self.context.logical.0 as f32;
        let h = self.visual_height.unwrap_or(self.context.logical.1 as f32);
        if self.mode_merging && (self.mode_stretch < 0.99999 || h > BAR_H + 0.01) {
            let vx = destination.0 as f32 / self.config.width as f32;
            let vy = destination.1 as f32 / self.config.height as f32;
            let sx = self.context.raster_scale()[0] * vx;
            let sy = if self.visual_height.is_some() {
                self.render_scale * vy
            } else {
                self.context.raster_scale()[1] * vy
            };
            return mode_selector::merge_region(
                &self.curve,
                w,
                h,
                1.0 - self.mode_stretch,
                destination,
                (sx, sy),
                [self.pad_px as f32 * vx, self.pad_px as f32 * vy],
            );
        }
        if h <= BAR_H + 0.01 {
            let (dw, dh) = destination;
            if dw <= 0 || dh <= 0 {
                return Vec::new();
            }
            let (sx, sy, cy) = if self.visual_height.is_some() {
                let vx = dw as f32 / self.config.width as f32;
                let vy = dh as f32 / self.config.height as f32;
                (
                    self.context.raster_scale()[0] * vx * self.transition_pose[0],
                    self.render_scale * vy * self.transition_pose[1],
                    self.pad_px as f32 * vy + h * self.render_scale * vy * 0.5,
                )
            } else {
                let pad = self.context.logical_padding(self.pad_px);
                let vx = dw as f32 / (w + 2.0 * pad[0]);
                let vy = dh as f32 / (h + 2.0 * pad[1]);
                (
                    vx * self.transition_pose[0],
                    vy * self.transition_pose[1],
                    pad[1] * vy + h * 0.5 * vy * self.transition_pose[1],
                )
            };
            return mode_selector::region(
                &self.curve,
                w,
                self.mode_stretch,
                destination,
                (sx, sy),
                [dw as f32 * 0.5, cy],
            );
        }
        if let Some(h) = self.visual_height {
            let w = self.context.logical.0 as f32;
            let vx = destination.0 as f32 / self.config.width as f32;
            let vy = destination.1 as f32 / self.config.height as f32;
            let sx = self.context.raster_scale()[0] * vx * self.transition_pose[0];
            let sy = self.render_scale * vy * self.transition_pose[1];
            let center = [
                destination.0 as f32 * 0.5,
                self.pad_px as f32 * vy + h * self.render_scale * vy * 0.5,
            ];
            return self
                .curve
                .region_at((w, h), destination, (sx, sy), self.params.radius, center);
        }
        self.curve.region_padded_axes(
            (self.context.logical.0 as f32, self.context.logical.1 as f32),
            destination,
            (self.transition_pose[0], self.transition_pose[1]),
            self.params.radius,
            self.context.logical_padding(self.pad_px),
        )
    }
}
