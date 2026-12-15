//! Ordered composition for the existing launcher backend.
//! Glyph commands preserve insertion order and are lowered into one Glyphon
//! batch. Analytic glass/shape rendering remains one fullscreen command.
use super::layers::{IconLayer, TextLayer};
use glyphon::TextArea;

pub enum GlyphCommand<'a> {
    Text(TextLayer<'a>),
    Icon(IconLayer<'a>),
}

pub struct GlyphBatch<'a> {
    areas: Vec<TextArea<'a>>,
}
impl<'a> GlyphBatch<'a> {
    pub fn new() -> Self {
        Self {
            areas: Vec::with_capacity(10),
        }
    }
    pub fn push(&mut self, command: GlyphCommand<'a>) {
        self.areas.push(match command {
            GlyphCommand::Text(layer) => layer.into_area(),
            GlyphCommand::Icon(layer) => layer.into_area(),
        });
    }
    pub fn into_areas(self) -> Vec<TextArea<'a>> {
        self.areas
    }

    /// Clip result glyphs to disjoint rectangles following the lower
    /// continuous contour. Header and calculator layers keep their
    /// own bounds. No offscreen texture, stencil or additional GPU pass.
    pub fn into_areas_with_result_clip(
        self,
        result_top: i32,
        bands: &[[i32; 4]],
    ) -> Vec<TextArea<'a>> {
        let mut out = Vec::with_capacity(self.areas.len());
        for area in self.areas {
            if area.bounds.top < result_top {
                out.push(area);
                continue;
            }
            for &[l, t, r, b] in bands {
                let bounds = glyphon::TextBounds {
                    left: area.bounds.left.max(l),
                    top: area.bounds.top.max(t),
                    right: area.bounds.right.min(r),
                    bottom: area.bounds.bottom.min(b),
                };
                if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
                    continue;
                }
                // Glyphon looks up (and may rasterize) each supplied icon
                // before checking its bounds. A result icon area has an empty
                // anchor buffer and one vertically ordered, pixel-snapped column.
                let mut custom_glyphs = area.custom_glyphs;
                if !custom_glyphs.is_empty() {
                    custom_glyphs = icons_in_band(&area, bounds.top, bounds.bottom);
                    if custom_glyphs.is_empty() {
                        continue;
                    }
                }
                out.push(TextArea {
                    buffer: area.buffer,
                    left: area.left,
                    top: area.top,
                    scale: area.scale,
                    bounds,
                    default_color: area.default_color,
                    custom_glyphs,
                });
            }
        }
        out
    }
}

/// Result rows are taller than their icons, so both tops and bottoms
/// increase monotonically. Match Glyphon's independent pixel rounding
/// of the origin and height, including icons straddling a clip boundary.
fn icons_in_band<'a>(area: &TextArea<'a>, top: i32, bottom: i32) -> &'a [glyphon::CustomGlyph] {
    let y = |icon: &glyphon::CustomGlyph| (area.top + icon.top * area.scale).round() as i32;
    let icons = area.custom_glyphs;
    let start = icons.partition_point(|g| y(g) + (g.height * area.scale).round() as i32 <= top);
    let remaining = &icons[start..];
    let len = remaining.partition_point(|g| y(g) < bottom);
    &remaining[..len]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    Analytic,
    Glyphs,
}
pub const LAUNCHER_PASSES: [PassKind; 2] = [PassKind::Analytic, PassKind::Glyphs];

/// A raster-space placement within a target. Viewport and scissor use the
/// same rectangle, as in the approved launcher renderer. A future backend
/// can place several separately prepared batches in distinct rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterPlacement {
    pub origin: [u32; 2],
    pub size: [u32; 2],
}
impl RasterPlacement {
    pub fn panel(size: (u32, u32), pad: u32) -> Self {
        Self {
            origin: [pad, pad],
            size: [size.0, size.1],
        }
    }
    pub fn apply(self, pass: &mut wgpu::RenderPass<'_>) {
        let [x, y] = self.origin;
        let [w, h] = self.size;
        pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
        pass.set_scissor_rect(x, y, w, h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_order_is_background_then_glyphs() {
        assert_eq!(LAUNCHER_PASSES, [PassKind::Analytic, PassKind::Glyphs]);
    }
    #[test]
    fn result_bands_keep_exactly_the_visible_icons_at_fractional_scales() {
        use glyphon::{Buffer, Color, CustomGlyph, Metrics, TextBounds};
        let anchor = Buffer::new_empty(Metrics::new(14., 53.));
        for scale in [1.0, 1.1, 1.2, 1.5, 2.0] {
            for scroll in [0., 8.5, 24.9, 1320.75, 4141., 4300.] {
                let icons: Vec<_> = (0..80)
                    .map(|id| {
                        let size = if id % 2 == 0 { 34. } else { 27. };
                        CustomGlyph {
                            id,
                            left: 20.,
                            top: 61. + id as f32 * 53. + (53. - size) / 2. - scroll,
                            width: size,
                            height: size,
                            color: None,
                            snap_to_physical_pixel: true,
                            metadata: 0,
                        }
                    })
                    .collect();
                let mut batch = GlyphBatch::new();
                batch.push(GlyphCommand::Icon(IconLayer {
                    buffer: &anchor,
                    left: 0.,
                    top: 0.,
                    scale,
                    bounds: TextBounds {
                        left: 0,
                        top: 60,
                        right: 540,
                        bottom: 600,
                    },
                    default_color: Color::rgb(255, 255, 255),
                    glyphs: &icons,
                }));
                let bands = [[0, 60, 540, 558], [1, 558, 539, 575], [3, 575, 537, 600]];
                let areas = batch.into_areas_with_result_clip(60, &bands);
                for [_, top, _, bottom] in bands {
                    let expected: Vec<_> = icons
                        .iter()
                        .filter(|g| {
                            let y = (g.top * scale).round() as i32;
                            y < bottom && y + (g.height * scale).round() as i32 > top
                        })
                        .map(|g| g.id)
                        .collect();
                    let actual: Vec<_> = areas
                        .iter()
                        .filter(|a| a.bounds.top == top)
                        .flat_map(|a| a.custom_glyphs)
                        .map(|g| g.id)
                        .collect();
                    assert_eq!(
                        actual, expected,
                        "scale={scale}, scroll={scroll}, band={top}"
                    );
                }
            }
        }
    }

    #[test]
    fn placement_preserves_legacy_padded_viewport() {
        assert_eq!(
            RasterPlacement::panel((696, 65), 115),
            RasterPlacement {
                origin: [115, 115],
                size: [696, 65]
            }
        );
        assert_eq!(
            RasterPlacement::panel((580, 54), 0),
            RasterPlacement {
                origin: [0, 0],
                size: [580, 54]
            }
        );
    }
}

// The launcher uses a specialized analytic layer for its glass, shadow and
// internal controls, followed by ordered text/icon commands. Generic windows
// lower LayerNode commands through GroupRenderer; both preserve paint order.

/// Both scene backends use the same color attachment contract. Specialized
/// material pipelines are not forced into the generic panel shader.
pub(super) fn begin_color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    label: &str,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
/// A root composition either paints directly or isolates the whole scene for
/// an effect. The neutral path never needs a temporary texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootComposition {
    Direct,
    Isolated,
}
impl RootComposition {
    pub fn from_pose(pose: [f32; 4]) -> Self {
        if pose == [1.0, 1.0, 1.0, 0.0] {
            Self::Direct
        } else {
            Self::Isolated
        }
    }
    pub fn isolated(self) -> bool {
        self == Self::Isolated
    }
}
#[cfg(test)]
mod root_tests {
    use super::*;
    #[test]
    fn neutral_path_has_no_group() {
        assert!(!RootComposition::from_pose([1.0, 1.0, 1.0, 0.0]).isolated());
        assert!(RootComposition::from_pose([1.0, 1.0, 0.8, 0.0]).isolated());
        assert!(RootComposition::from_pose([1.0, 1.0, 1.0, 2.0]).isolated());
    }
}

/// Shared isolated render target, used by both root effects and nested groups.
/// Color format and dimensions are fixed for the lifetime of a target.
pub(super) struct ColorTarget {
    // Only the shell copies from the texture. The launcher retains its view.
    #[cfg(not(feature = "launcher-only"))]
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}
impl ColorTarget {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        label: &str,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self {
            #[cfg(not(feature = "launcher-only"))]
            texture,
            view,
        }
    }
}
/// Shared GPU destination for either the root or the result overlay.
pub(super) struct CompositeTarget<'a> {
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub destination: &'a wgpu::TextureView,
    pub scale: f32,
    pub size: (u32, u32),
}

/// Whole-scene transform and blur. Owns the root target and its binding;
/// material renderers remain responsible only for painting their content.
pub(super) struct RootEffect {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    target: Option<ColorTarget>,
    binding: Option<wgpu::BindGroup>,
    key: Option<(wgpu::TextureFormat, (u32, u32))>,
}
impl RootEffect {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::with_blend(device, format, None)
    }
    pub fn new_overlay(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self::with_blend(
            device,
            format,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        )
    }
    fn with_blend(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> Self {
        let transition_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("launcher transition"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/transition.wgsl").into(),
            ),
        });
        let transition_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("launcher transition"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &transition_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &transition_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let transition_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("transition pose"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let transition_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline: transition_pipeline,
            uniform: transition_uniform,
            sampler: transition_sampler,
            target: None,
            binding: None,
            key: None,
        }
    }
    pub fn release(&mut self) {
        self.binding = None;
        self.target = None;
        self.key = None;
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        pose: [f32; 4],
    ) -> Option<wgpu::TextureView> {
        if !RootComposition::from_pose(pose).isolated() {
            self.release();
            return None;
        }
        if self.key != Some((format, size)) {
            let target = ColorTarget::new(device, format, size, "transition scene");
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("transition bindings"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&target.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.uniform.as_entire_binding(),
                    },
                ],
            });
            self.target = Some(target);
            self.binding = Some(binding);
            self.key = Some((format, size));
        }
        // The binding already holds this exact default view. Clone its handle
        // instead of creating another driver object on every animated frame.
        self.target.as_ref().map(|t| t.view.clone())
    }
    /// Composite only the isolated result glyphs over existing glass. The
    /// disjoint clip bands prevent blurred pixels spilling into the header
    /// or beyond the rounded result outline.
    pub fn encode_overlay(
        &self,
        target: CompositeTarget<'_>,
        blur: f32,
        pad: u32,
        bands: &[[i32; 4]],
    ) {
        let CompositeTarget {
            queue,
            encoder,
            destination,
            scale,
            size,
        } = target;
        let Some(binding) = self.binding.as_ref() else {
            return;
        };
        if bands.is_empty() {
            return;
        }
        let uniform = [
            1.0,
            1.0,
            1.0,
            blur * scale,
            0.0,
            0.0,
            size.0 as f32,
            size.1 as f32,
        ];
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&uniform));
        let mut pass = begin_color_pass(
            encoder,
            destination,
            wgpu::LoadOp::Load,
            "result glyph blur composite",
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, binding, &[]);
        for &[l, t, r, b] in bands {
            let x = (pad + l.max(0) as u32).min(size.0);
            let y = (pad + t.max(0) as u32).min(size.1);
            let right = (pad + r.max(0) as u32).min(size.0);
            let bottom = (pad + b.max(0) as u32).min(size.1);
            if right > x && bottom > y {
                pass.set_scissor_rect(x, y, right - x, bottom - y);
                pass.draw(0..3, 0..1);
            }
        }
    }
    pub fn encode(
        &self,
        target: CompositeTarget<'_>,
        pose: [f32; 4],
        center: [f32; 2],
        paint_bottom: Option<u32>,
    ) {
        let CompositeTarget {
            queue,
            encoder,
            destination,
            scale,
            size,
        } = target;
        let Some(binding) = self.binding.as_ref() else {
            return;
        };
        let [sx, sy, alpha, blur] = pose;
        let uniform = [
            sx,
            sy,
            alpha,
            blur * scale,
            center[0],
            center[1],
            size.0 as f32,
            size.1 as f32,
        ];
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&uniform));
        let mut pass = begin_color_pass(
            encoder,
            destination,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            "transition composite",
        );
        if let Some(bottom) = paint_bottom {
            let bottom =
                super::scale::effect_paint_height(bottom, center[1], sy, blur * scale, size.1);
            pass.set_scissor_rect(0, 0, size.0, bottom);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, binding, &[]);
        pass.draw(0..3, 0..1);
    }
}
