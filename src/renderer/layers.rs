//! Resolved, backend-independent glass panel paint data.
//! The existing shader still draws one panel at a time; this type does not
//! allocate a texture, create a Wayland surface, or introduce a render pass.
use super::{GlassParams, scale::RenderContext, scene::Presentation};
use crate::geometry::{Curve, shadow_profile};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLayer {
    pub logical_size: [f32; 2],
    pub panel: [f32; 4],
    pub outline: [f32; 4],
    pub effects: [f32; 4],
    pub margin: [f32; 4],
}

impl GlassLayer {
    /// Resolve the existing launcher material for a supplied curve and viewport.
    /// The caller owns the curve, so a future panel can use another shape.
    pub fn resolve(
        params: &GlassParams,
        context: RenderContext,
        curve: &Curve,
        continuous: bool,
        pad_px: u32,
        destination: Option<(i32, i32)>,
        presentation: Presentation,
    ) -> Self {
        let [content_scale_x, content_scale_y] = presentation.scale;
        let (width, height) = context.buffer;
        let (lw, lh) = (context.logical.0 as f32, context.logical.1 as f32);
        // Use the surface's actual current logical size, minus padding, rather
        // than the requested target or a collapsed/expanded mode flag.
        let (vw, vh) = destination
            .map(|(dw, dh)| {
                (
                    dw.max(1) as f32 * width as f32 / (width + 2 * pad_px) as f32,
                    dh.max(1) as f32 * height as f32 / (height + 2 * pad_px) as f32,
                )
            })
            .unwrap_or((lw, lh));
        let [shadow_opacity, shadow_sigma, shadow_offset] = shadow_profile(
            vw * content_scale_x,
            vh * content_scale_y,
            params.shadow_opacity,
            params.shadow_softness,
            params.shadow_offset_y,
        );
        let (hw, hh, r) = curve.panel(lw, lh, params.radius);
        Self {
            logical_size: [lw, lh],
            panel: [hw, hh, r, if continuous { curve.span } else { 0.0 }],
            outline: [
                params.outline_rgb[0],
                params.outline_rgb[1],
                params.outline_rgb[2],
                params.outline_opacity,
            ],
            effects: [
                params.outline_width,
                if continuous { shadow_opacity } else { 0.0 },
                shadow_sigma,
                shadow_offset,
            ],
            margin: [pad_px as f32, pad_px as f32, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_layer_geometry_is_independent_of_raster_scale() {
        let params = GlassParams::default();
        for height in [54, 55, 100, 580] {
            let curve = Curve::for_height(params.corner_transition, params.radius, height as f32);
            let mut reference = None;
            for scale in [1.0, 1.2, 1.4, 1.6, 2.0] {
                let context = RenderContext::new(580, height, scale, scale);
                let layer = GlassLayer::resolve(
                    &params,
                    context,
                    &curve,
                    true,
                    (96.0 * scale).round() as u32,
                    None,
                    Presentation::default(),
                );
                let values = (
                    layer.logical_size,
                    layer.panel,
                    layer.outline,
                    layer.effects,
                );
                if let Some(expected) = reference {
                    assert_eq!(values, expected);
                } else {
                    reference = Some(values);
                }
            }
        }
    }
    #[test]
    fn legacy_path_disables_client_shadow_and_continuous_span() {
        let params = GlassParams::default();
        let context = RenderContext::new(580, 54, 1.2, 1.2);
        let curve = Curve::for_height(params.corner_transition, params.radius, 54.0);
        let layer = GlassLayer::resolve(
            &params,
            context,
            &curve,
            false,
            0,
            None,
            Presentation::default(),
        );
        assert_eq!(layer.panel[3], 0.0);
        assert_eq!(layer.effects[1], 0.0);
        assert_eq!(layer.margin, [0.0; 4]);
    }
}

// Glyphon is the current text backend. These borrowed paint descriptions
// deliberately preserve its calibrated raster-space origins and clip bounds.
// They are lowered in the existing draw order, without extra allocations.
use glyphon::{Buffer, Color as TextColor, CustomGlyph, TextArea, TextBounds};

pub struct TextLayer<'a> {
    pub buffer: &'a Buffer,
    pub left: f32,
    pub top: f32,
    pub scale: f32,
    pub bounds: TextBounds,
    pub default_color: TextColor,
}
impl<'a> TextLayer<'a> {
    pub fn into_area(self) -> TextArea<'a> {
        TextArea {
            buffer: self.buffer,
            left: self.left,
            top: self.top,
            scale: self.scale,
            bounds: self.bounds,
            default_color: self.default_color,
            custom_glyphs: &[],
        }
    }
}

pub struct IconLayer<'a> {
    pub buffer: &'a Buffer,
    pub left: f32,
    pub top: f32,
    pub scale: f32,
    pub bounds: TextBounds,
    pub default_color: TextColor,
    pub glyphs: &'a [CustomGlyph],
}
impl<'a> IconLayer<'a> {
    pub fn into_area(self) -> TextArea<'a> {
        TextArea {
            buffer: self.buffer,
            left: self.left,
            top: self.top,
            scale: self.scale,
            bounds: self.bounds,
            default_color: self.default_color,
            custom_glyphs: self.glyphs,
        }
    }
}

/// Resolved corner styles for the existing analytic shape shader.
/// Inner shapes retain their legacy smoothing; outer contour uses GlassLayer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeLayer {
    pub corners: [f32; 4],
}
impl ShapeLayer {
    pub fn resolve(params: &GlassParams) -> Self {
        Self {
            corners: [
                params.corner_smoothing_panel,
                params.corner_smoothing_row,
                params.corner_smoothing_card,
                params.corner_smoothing_small,
            ],
        }
    }
}
#[cfg(test)]
mod shape_tests {
    use super::*;
    #[test]
    fn corner_channels_keep_the_shader_order() {
        let p = GlassParams {
            corner_smoothing_panel: 0.1,
            corner_smoothing_row: 0.2,
            corner_smoothing_card: 0.3,
            corner_smoothing_small: 0.4,
            ..Default::default()
        };
        assert_eq!(ShapeLayer::resolve(&p).corners, [0.1, 0.2, 0.3, 0.4]);
    }
}
