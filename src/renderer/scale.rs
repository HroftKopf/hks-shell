//! Logical dimensions are authoritative; buffer rounding is raster-only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderContext {
    pub logical: (u32, u32),
    pub display_scale: f32,
    pub render_scale: f32,
    pub buffer: (u32, u32),
}
/// A design-space length, independent of output resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalPx(pub f32);
impl LogicalPx {
    /// Migrate a legacy physical anchor measured at the approved 1.2 scale.
    pub fn from_reference_raster(value: f32) -> Self {
        Self(value / 1.2)
    }
    pub fn raster(self, context: RenderContext) -> f32 {
        self.0 * context.render_scale
    }
}
impl RenderContext {
    pub fn new(width: u32, height: u32, display_scale: f32, render_scale: f32) -> Self {
        let logical = (width.max(1), height.max(1));
        let buffer = (
            (logical.0 as f32 * render_scale).round().max(1.0) as u32,
            (logical.1 as f32 * render_scale).round().max(1.0) as u32,
        );
        Self {
            logical,
            display_scale,
            render_scale,
            buffer,
        }
    }
    pub fn raster_scale(self) -> [f32; 2] {
        [
            self.buffer.0 as f32 / self.logical.0 as f32,
            self.buffer.1 as f32 / self.logical.1 as f32,
        ]
    }
    pub fn logical_padding(self, pad: u32) -> [f32; 2] {
        let [sx, sy] = self.raster_scale();
        [pad as f32 / sx, pad as f32 / sy]
    }
    /// Exact inverse of the shader's raster-to-design transform.
    pub fn surface_to_logical(
        self,
        point: [f32; 2],
        destination: (i32, i32),
        pad: u32,
        animation: [f32; 2],
    ) -> [f32; 2] {
        let [sx, sy] = self.raster_scale();
        let px =
            point[0] * (self.buffer.0 + 2 * pad) as f32 / destination.0.max(1) as f32 - pad as f32;
        let py =
            point[1] * (self.buffer.1 + 2 * pad) as f32 / destination.1.max(1) as f32 - pad as f32;
        let cx = self.buffer.0 as f32 * 0.5;
        [
            (cx + (px - cx) / animation[0].max(0.001)) / sx,
            py / animation[1].max(0.001) / sy,
        ]
    }
    pub fn resized(self, width: u32, height: u32) -> Self {
        Self::new(width, height, self.display_scale, self.render_scale)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_matches_shader_for_all_scales_heights_and_intro_transforms() {
        for scale in [1.0, 1.1, 1.2, 1.25, 1.5, 2.0] {
            for h in 54..=720 {
                let c = RenderContext::new(580, h, scale, scale);
                let pad = (96.0 * scale).round() as u32;
                let [sx, sy] = c.raster_scale();
                for animation in [[1.0, 1.0], [0.98, 0.97], [0.95, 0.9]] {
                    let dest = (772, h as i32 + 192);
                    for p in [[0.0, 0.0], [290.0, h as f32 * 0.5], [580.0, h as f32]] {
                        let bx = pad as f32 + (290.0 + (p[0] - 290.0) * animation[0]) * sx;
                        let by = pad as f32 + p[1] * animation[1] * sy;
                        let screen = [
                            bx * dest.0 as f32 / (c.buffer.0 + 2 * pad) as f32,
                            by * dest.1 as f32 / (c.buffer.1 + 2 * pad) as f32,
                        ];
                        let result = c.surface_to_logical(screen, dest, pad, animation);
                        assert!((result[0] - p[0]).abs() < 0.001);
                        assert!((result[1] - p[1]).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn legacy_anchors_preserve_reference_and_scale_proportionally() {
        for anchor in [0.7, 17.5, 19.0, 69.6, 64.0, 84.0] {
            let logical = LogicalPx::from_reference_raster(anchor);
            for scale in [1.0, 1.1, 1.2, 1.25, 1.4, 1.5, 1.6, 2.0] {
                for h in [54, 55, 56, 100, 720] {
                    let ctx = RenderContext::new(580, h, scale, scale);
                    let actual = logical.raster(ctx);
                    assert!((actual / scale - anchor / 1.2).abs() < 0.0001);
                    if scale == 1.2 {
                        assert!((actual - anchor).abs() < 0.0001);
                    }
                }
            }
        }
    }

    #[test]
    fn rounding_never_changes_design() {
        for scale in [1.0, 1.1, 1.2, 1.25, 1.5, 2.0] {
            for h in 54..=720 {
                let c = RenderContext::new(580, h, scale, scale);
                let [sx, sy] = c.raster_scale();
                assert_eq!(c.logical, (580, h));
                assert!((c.buffer.0 as f32 / sx - 580.0).abs() < 0.001);
                assert!((c.buffer.1 as f32 / sy - h as f32).abs() < 0.001);
            }
        }
    }
}

/// Backing canvas capacity is independent of the current visual height.
pub fn canvas_height(required: i32) -> i32 {
    required.max(720).saturating_add(63) / 64 * 64
}
#[cfg(test)]
mod canvas_tests {
    use super::*;
    #[test]
    fn capacity_is_stable_through_normal_growth() {
        for h in 54..=720 {
            assert_eq!(canvas_height(h), 768);
        }
        assert!(canvas_height(900) >= 900);
    }
}

/// Limit analytic work to the visible panel and its original shadow padding.
pub fn canvas_paint_height(height: f32, scale: f32, pad: u32, capacity: u32) -> u32 {
    ((height * scale).ceil() as u32)
        .saturating_add(pad.saturating_mul(2))
        .clamp(1, capacity.max(1))
}
/// Undo the full-scene root transform in backing-buffer coordinates.
pub fn inverse_root(
    point: [f32; 2],
    destination: (i32, i32),
    buffer: (u32, u32),
    center: [f32; 2],
    pose: [f32; 4],
) -> [f32; 2] {
    let px = point[0] * buffer.0 as f32 / destination.0.max(1) as f32;
    let py = point[1] * buffer.1 as f32 / destination.1.max(1) as f32;
    [
        center[0] + (px - center[0]) / pose[0].max(0.001),
        center[1] + (py - center[1]) / pose[1].max(0.001),
    ]
}
#[cfg(test)]
mod fixed_canvas_contract {
    use super::*;
    #[test]
    fn paint_height_preserves_padding_and_capacity() {
        assert_eq!(canvas_paint_height(54.0, 1.2, 115, 1152), 295);
        assert_eq!(canvas_paint_height(54.5, 1.2, 115, 1152), 296);
        assert_eq!(canvas_paint_height(768.0, 1.2, 115, 1152), 1152);
    }
    #[test]
    fn inverse_root_matches_centered_gpu_transition() {
        let buffer = (926, 1152);
        let dest = (772, 960);
        let center = [463.0, 147.4];
        for pose in [[1.0, 1.0, 1.0, 0.0], [1.15, 0.95, 0.5, 0.0]] {
            for p in [[115.0, 115.0], [463.0, 147.4], [811.0, 179.8]] {
                let screen = [
                    (center[0] + (p[0] - center[0]) * pose[0]) * dest.0 as f32 / buffer.0 as f32,
                    (center[1] + (p[1] - center[1]) * pose[1]) * dest.1 as f32 / buffer.1 as f32,
                ];
                let actual = inverse_root(screen, dest, buffer, center, pose);
                assert!((actual[0] - p[0]).abs() < 0.001 && (actual[1] - p[1]).abs() < 0.001);
            }
        }
    }
}

/// Conservative lower edge of the destination effect support. The shader's
/// five taps extend by blur_px in source coordinates; add two texels for
/// bilinear filtering and rounding. The whole target is still cleared.
pub fn effect_paint_height(
    source_bottom: u32,
    center_y: f32,
    scale_y: f32,
    blur_px: f32,
    target_height: u32,
) -> u32 {
    if source_bottom >= target_height
        || !center_y.is_finite()
        || !scale_y.is_finite()
        || scale_y <= 0.0
        || !blur_px.is_finite()
    {
        return target_height.max(1);
    }
    let bottom = center_y + (source_bottom as f32 + blur_px.max(0.0) + 2.0 - center_y) * scale_y;
    (bottom.ceil() as u32).clamp(1, target_height.max(1))
}
#[cfg(test)]
mod effect_bounds_tests {
    use super::*;
    #[test]
    fn includes_transformed_kernel_and_filter_support() {
        for center in [147.4, 400.0] {
            for sy in [0.95, 1.0, 1.15] {
                for blur in [0.0, 6.0, 14.4] {
                    let b = effect_paint_height(295, center, sy, blur, 1152);
                    assert!(b as f32 >= center + (295.0 + blur + 1.0 - center) * sy);
                    assert!(b < 1152);
                }
            }
        }
        assert_eq!(effect_paint_height(1152, 147.4, 0.95, 0.0, 1152), 1152);
    }
}
