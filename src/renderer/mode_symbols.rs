//! Detached mode icons: fractional GPU quads over a fixed padded mask array.
//! No per-frame SVG rasterization, opacity buckets, or Glyphon pixel snapping.
use super::{BAR_H, MODE_ICON, MODE_ICONS, icons, mode_selector};
const SIZE: u32 = 128;
const LEVELS: u32 = mode_selector::BLUR_LEVELS as u32 + 1;
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Symbol {
    rect: [f32; 4],
    color: [f32; 4],
    meta: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    viewport: [f32; 4],
    symbols: [Symbol; 3],
}
pub(super) struct ModePaint {
    pub stretch: f32,
    pub merging: bool,
    pub selected: f32,
    pub hover: Option<usize>,
    pub symbol: [u8; 3],
    pub opacity: f32,
}

pub(super) struct ModeSymbols {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    srgb: bool,
}
impl ModeSymbols {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mode symbol masks"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 3 * LEVELS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, name) in MODE_ICONS.iter().enumerate() {
            for (j, mask) in icons::mode_symbol_masks(name, SIZE, LEVELS - 1)
                .into_iter()
                .enumerate()
            {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: i as u32 * LEVELS + j as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &mask,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIZE),
                        rows_per_image: Some(SIZE),
                    },
                    wgpu::Extent3d {
                        width: SIZE,
                        height: SIZE,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mode symbols uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mode symbol layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mode symbol bind"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mode symbol pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fractional mode symbols"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/mode_symbols.wgsl").into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fractional mode symbols"),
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
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
        Self {
            pipeline,
            bind,
            uniform,
            srgb: format.is_srgb(),
        }
    }
    /// Update one small uniform. The caller uses the existing panel viewport.
    pub fn prepare(
        &self,
        queue: &wgpu::Queue,
        context: super::RenderContext,
        paint: ModePaint,
    ) -> bool {
        let w = context.logical.0 as f32;
        let h = context.logical.1 as f32;
        let [sx, sy] = context.raster_scale();
        let ModePaint {
            stretch: p,
            merging,
            selected,
            hover,
            symbol,
            opacity,
        } = paint;
        let size = MODE_ICON * mode_selector::unit(w) * 4.0 / 3.0;
        let mut visible = false;
        let symbols = std::array::from_fn(|i| {
            let t = 1.0 - p;
            let a = if merging {
                mode_selector::merge_icon_alpha(w, t, i)
            } else {
                mode_selector::icon_alpha(p, i)
            } * opacity;
            visible |= a > 0.0;
            let blur = if merging {
                mode_selector::merge_icon_blur(t)
            } else {
                mode_selector::icon_blur(p, i)
            };
            let cx = mode_selector::center(w, if merging { 1.0 } else { p }, i);
            let left = cx - size * 0.5;
            let clip = if merging {
                (mode_selector::merge_shape(w, t)[0] - 0.5 - left) / size
            } else {
                -1.0
            };
            let rgb = if (hover == Some(i) || selected == (i + 1) as f32) && p >= 1.0 && !merging {
                [133, 143, 148]
            } else {
                symbol
            };
            let [r, g, b] = rgb.map(|c| {
                let v = c as f32 / 255.0;
                if self.srgb {
                    if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                } else {
                    v
                }
            });
            Symbol {
                rect: [left * sx, (BAR_H - size) * 0.5 * sy, size * sx, size * sy],
                color: [r, g, b, a],
                meta: [blur, clip, 1.0 / (size * sx).max(1.0), 0.0],
            }
        });
        if visible {
            queue.write_buffer(
                &self.uniform,
                0,
                bytemuck::bytes_of(&Uniform {
                    viewport: [w * sx, h * sy, 0.0, 0.0],
                    symbols,
                }),
            );
        }
        visible
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.draw(0..6, 0..3);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uniform_alignment() {
        assert_eq!(std::mem::size_of::<Uniform>(), 160);
        assert_eq!(std::mem::size_of::<Symbol>(), 48);
    }
}
