//! Experimental bridge to upstream liquid-rust (MIT OR Apache-2.0).
//! Only the local, opaque Glass Lab uses this backend. No desktop capture.
use crate::renderer::{groups::GroupRenderer, hierarchy::LayerNode, scale::RenderContext};
use liquid_rust::{Frame, Glass, GlassId, Material, Rect, Renderer, Scene, Shape};

// Keep the upstream optical shader intact. Tune only its public material.
fn material(bypass: bool, level: u8) -> Material {
    if bypass {
        return Material::identity();
    }
    let (refraction, depth, frost) = match level {
        1 => (0.78, 28.0, 0.8),
        2 => (0.90, 34.0, 1.2),
        _ => (1.0, 40.0, 1.8),
    };
    Material {
        refraction,
        depth,
        frost,
        dispersion: 0.05,
        ..Material::clear_bar()
    }
}

// Render at exactly twice the surface raster density, then resolve four
// subpixels in linear color. This also filters the steep refraction field,
// not merely the geometric outline. Fall back to native size on small GPUs.
fn sample_factor(size: (u32, u32), limit: u32) -> u32 {
    if size.0 <= limit / 2 && size.1 <= limit / 2 {
        2
    } else {
        1
    }
}

const CORNER_RADIUS: f32 = 30.0;

struct Resolve {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}
impl Resolve {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass lab SSAA source"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass lab resolve layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass lab 2x2 resolve"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../assets/shaders/lab_resolve.wgsl").into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass lab 2x2 resolve"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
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
        Self { layout, pipeline }
    }
    fn bind(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass lab supersampled image"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bind: &wgpu::BindGroup,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glass lab resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

pub(crate) struct LiquidLab {
    renderer: Renderer,
    scene: Scene,
    lens: GlassId,
    content: Option<(wgpu::Texture, wgpu::TextureView)>,
    supersampled: Option<(wgpu::Texture, wgpu::TextureView, wgpu::BindGroup)>,
    resolve: Resolve,
    cache_key: Option<((u32, u32), bool, u8)>,
    format: wgpu::TextureFormat,
}

impl LiquidLab {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let mut scene = Scene::new();
        // Our Wayland host owns dragging. Avoid introducing a second motion
        // engine while comparing the actual optical material.
        scene.physics = false;
        scene.glass_on_glass = false;
        scene.appearance.adapt_to_content = false;
        // A 48pt radius consumes the whole half-height, causing upstream's
        // smoothing budget to collapse to zero. 30pt leaves room for 60%.
        let lens = scene.add(
            Glass::new(Rect::new(310.0, 145.0, 240.0, 96.0))
                .shape(Shape::Rounded(CORNER_RADIUS))
                .material(material(false, 3)),
        );
        scene.update(0.0);
        Self {
            renderer: Renderer::new(device, format),
            scene,
            lens,
            content: None,
            supersampled: None,
            resolve: Resolve::new(device, format),
            cache_key: None,
            format,
        }
    }

    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        host: &mut GroupRenderer,
        background: &LayerNode,
        context: RenderContext,
        pos: [f32; 2],
        bypass: bool,
        level: u8,
    ) {
        let factor = sample_factor(context.buffer, device.limits().max_texture_dimension_2d);
        let size = (context.buffer.0 * factor, context.buffer.1 * factor);
        let high = RenderContext {
            buffer: size,
            render_scale: context.render_scale * factor as f32,
            ..context
        };
        if self.content.is_none()
            || self.cache_key.map(|k| k.0) != Some(size)
            || self.supersampled.is_some() != (factor == 2)
        {
            self.content = Some(texture(
                device,
                self.format,
                size,
                "liquid-rust lab content",
            ));
            self.supersampled = if factor == 2 {
                let (tex, view) = texture(
                    device,
                    self.format,
                    size,
                    "liquid-rust lab supersampled output",
                );
                let bind = self.resolve.bind(device, &view);
                Some((tex, view, bind))
            } else {
                None
            };
            self.cache_key = None;
            eprintln!(
                "[glass-lab] SSAA {factor}x{factor}: {}x{} -> {}x{}",
                size.0, size.1, context.buffer.0, context.buffer.1
            );
        }
        let (_, content) = self.content.as_ref().unwrap();
        let key = (size, bypass, level);
        let changed = self.cache_key != Some(key);
        if changed {
            // The footer changes when Space toggles the comparison.
            // Moving the lens alone never rebuilds the background.
            host.encode(device, queue, encoder, content, background, high);
        }
        self.scene
            .place(self.lens, Rect::new(pos[0], pos[1], 240.0, 96.0));
        self.scene.set_material(self.lens, material(bypass, level));
        self.scene.update(0.0);
        let optical_target = self
            .supersampled
            .as_ref()
            .map_or(target, |(_, view, _)| view);
        self.renderer.render(
            device,
            queue,
            encoder,
            &Frame {
                content,
                target: optical_target,
                size,
                scale: high.raster_scale()[0],
                content_changed: changed,
            },
            &self.scene,
        );
        if let Some((_, _, bind)) = self.supersampled.as_ref() {
            self.resolve.encode(encoder, target, bind);
        }
        self.cache_key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lab_uses_light_frost_and_low_dispersion() {
        let m = material(false, 3);
        assert_eq!(m.frost, 1.8);
        assert_eq!(m.refraction, 1.0);
        assert_eq!(m.depth, 40.0);
        assert_eq!(m.dispersion, 0.05);
        assert!(material(false, 1).frost < material(false, 2).frost);
        assert!(material(false, 2).refraction < m.refraction);
        assert_eq!(material(true, 3), Material::identity());
    }
    #[test]
    fn radius_leaves_room_for_real_continuous_corners() {
        let (_, exponent) = liquid_rust::smooth_corner(CORNER_RADIUS, 0.6, 48.0);
        assert!(exponent > 2.0);
    }
    #[test]
    fn ssaa_uses_two_samples_per_axis_and_respects_limits() {
        assert_eq!(sample_factor((1056, 624), 8192), 2);
        assert_eq!(sample_factor((4097, 624), 8192), 1);
    }
}
