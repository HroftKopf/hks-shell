//! Isolated composition of positioned panels. The legacy launcher does not
//! instantiate this backend. One reusable texture per simultaneous group depth.
use super::{
    hierarchy::{CompositeCommand, LayerNode, PositionedPanel, Rect},
    panels::{Panel, PanelRenderer, PanelUniform},
    scale::RenderContext,
};
use wgpu::util::DeviceExt;

use super::composition::ColorTarget;

#[cfg(not(feature = "lab"))]
const CONTROL_SHADER: (&str, &str) = (
    include_str!("../../assets/shaders/control_glass.wgsl"),
    "fs_main",
);
#[cfg(feature = "lab")]
const CONTROL_SHADER: (&str, &str) = (
    concat!(
        include_str!("../../assets/shaders/control_glass.wgsl"),
        "\n",
        include_str!("../../assets/shaders/lab_glass.wgsl")
    ),
    "fs_lab",
);

struct GroupSlot {
    buffer: wgpu::Buffer,
    bind: wgpu::BindGroup,
    snapshot: PanelUniform,
    depth: usize,
}
#[derive(Clone, Copy)]
enum PreparedDraw {
    Clear,
    Panel(usize, [u32; 4]),
    Glass(usize, [u32; 4]),
    Text(usize, [u32; 4]),
    Composite(usize, [u32; 4]),
}
struct PreparedFrame {
    draws: Vec<(usize, PreparedDraw)>,
    text_slot: usize,
    panel_slot: usize,
    group_slot: usize,
}

pub struct GroupRenderer {
    panels: PanelRenderer,
    text: super::scene_text::SceneText,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    glass_pipeline: wgpu::RenderPipeline,
    glass_layout: wgpu::BindGroupLayout,
    blur_pipeline: wgpu::RenderPipeline,
    backdrop: Option<(wgpu::Texture, wgpu::TextureView)>,
    blur_target: Option<ColorTarget>,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    targets: Vec<ColorTarget>,
    text_used: usize,
    panel_slots: Vec<super::panels::PreparedPanel>,
    curves: super::resources::CurveCache,
    group_slots: Vec<GroupSlot>,
}
impl GroupRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("isolated groups"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/group.wgsl").into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                        view_dimension: wgpu::TextureViewDimension::D2,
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
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("group pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("group pipeline"),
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
        let glass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass with separable blur"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                        view_dimension: wgpu::TextureViewDimension::D2,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let glass_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass pipeline layout"),
            bind_group_layouts: &[Some(&glass_layout)],
            immediate_size: 0,
        });
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("horizontal glass blur"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/control_blur.wgsl").into(),
            ),
        });
        let blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("horizontal glass blur"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &blur_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &blur_shader,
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
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("refractive control glass"),
            source: wgpu::ShaderSource::Wgsl(CONTROL_SHADER.0.into()),
        });
        let glass_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("refractive control glass"),
            layout: Some(&glass_pl),
            vertex: wgpu::VertexState {
                module: &glass_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &glass_shader,
                entry_point: Some(CONTROL_SHADER.1),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            panels: PanelRenderer::new(device, format),
            text: super::scene_text::SceneText::new(device, queue, format),
            layout,
            sampler,
            pipeline,
            glass_pipeline,
            glass_layout,
            blur_pipeline,
            backdrop: None,
            blur_target: None,
            format,
            size: (0, 0),
            targets: Vec::new(),
            text_used: 0,
            panel_slots: Vec::new(),
            curves: super::resources::CurveCache::default(),
            group_slots: Vec::new(),
        }
    }
    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32), depth: usize) {
        if self.size != size {
            self.targets.clear();
            self.group_slots.clear();
            self.backdrop = None;
            self.blur_target = None;
            self.size = size;
        }
        // Retain targets at the high-water depth until a resize; slots may reference them.
        while self.targets.len() < depth {
            self.targets.push(ColorTarget::new(
                device,
                self.format,
                size,
                "isolated group target",
            ));
        }
    }
    /// Clear and encode the entire tree. The caller owns submission/present.
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::TextureView,
        root: &LayerNode,
        context: RenderContext,
    ) {
        let rect = Rect([0.0, 0.0, context.logical.0 as f32, context.logical.1 as f32]);
        let commands = root.composition(rect);
        let mut depth = 0usize;
        let mut max_depth = 0usize;
        for c in &commands {
            match c {
                CompositeCommand::Begin { .. } => {
                    depth += 1;
                    max_depth = max_depth.max(depth);
                }
                CompositeCommand::End => depth -= 1,
                _ => {}
            }
        }
        self.ensure_targets(device, context.buffer, max_depth);
        let PreparedFrame {
            draws,
            text_slot,
            panel_slot,
            group_slot,
        } = self.prepare_draws(device, queue, commands, rect, context);
        let (passes, panel_pixels) =
            self.encode_draws(device, encoder, destination, &draws, context);
        if std::env::var_os("HKS_SETTINGS_PROFILE").is_some() {
            eprintln!(
                "[settings-render] passes={passes} panels={panel_slot} text={text_slot} groups={group_slot} analytic_pixels={panel_pixels} buffer={}x{}",
                context.buffer.0, context.buffer.1
            );
        }
        self.text_used = text_slot;
        // Keep a small high-water pool: hover/menu insertion must not churn
        // GPU buffers every time a single additional element appears.
        self.panel_slots.truncate(panel_slot.max(128));
        self.group_slots.truncate(group_slot.max(16));
    }

    fn prepare_draws(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        commands: Vec<CompositeCommand>,
        rect: Rect,
        context: RenderContext,
    ) -> PreparedFrame {
        let mut draws = vec![(0, PreparedDraw::Clear)];
        let mut groups: Vec<(f32, Option<PositionedPanel>, Rect, f32, f32, bool)> = Vec::new();
        let mut own_background = false;
        self.text.start(queue, context);
        let mut text_slot = 0;
        let mut panel_slot = 0;
        let mut group_slot = 0;
        for command in commands {
            match command {
                CompositeCommand::Begin {
                    opacity,
                    mask,
                    clip,
                    blur,
                    fade_top,
                    mask_extend_below,
                } => {
                    groups.push((opacity, mask, clip, blur, fade_top, mask_extend_below));
                    draws.push((groups.len(), PreparedDraw::Clear));
                    own_background = mask.is_some();
                }
                CompositeCommand::Draw(positioned, clip) => {
                    let panel = positioned.panel;
                    let scale = positioned.geometry_scale;
                    let curve = self.curves.get_rect(
                        panel.transition,
                        panel.radius / scale,
                        panel.rect[2] / scale,
                        panel.rect[3] / scale,
                    );
                    if let Some(mut uniform) =
                        PanelUniform::resolve_scaled(panel, context, clip, &curve, scale)
                    {
                        // The isolated parent applies its coverage once at End.
                        // Its own fill must not be multiplied by that coverage twice.
                        if groups.last().is_some_and(|(_, mask, _, _, _, _)| {
                            mask.is_some_and(|m: PositionedPanel| m.panel.rect == panel.rect)
                        }) {
                            // Only the first draw of the group is its own background (see flag below).
                            if own_background {
                                uniform.style[2] = 1.0;
                            }
                        }
                        own_background = false;
                        let Some(scissor) = uniform.scissor(context, true) else {
                            continue;
                        };
                        if let Some(slot) = self.panel_slots.get_mut(panel_slot) {
                            self.panels.update_uniform(queue, slot, uniform);
                        } else {
                            self.panel_slots
                                .push(self.panels.prepare_uniform(device, uniform));
                        }
                        let draw =
                            if panel.glass > 0.0 && !groups.is_empty() && uniform.style[2] < 0.5 {
                                PreparedDraw::Glass(panel_slot, scissor)
                            } else {
                                PreparedDraw::Panel(panel_slot, scissor)
                            };
                        draws.push((groups.len(), draw));
                        panel_slot += 1;
                    }
                }
                CompositeCommand::Text(label, clip) => {
                    if let Some(scissor) = glyph_scissor(clip, context)
                        && self
                            .text
                            .prepare(device, queue, text_slot, &label, clip, context)
                    {
                        draws.push((groups.len(), PreparedDraw::Text(text_slot, scissor)));
                        text_slot += 1;
                    }
                }
                CompositeCommand::Icon(icon, clip) => {
                    if let Some(scissor) = glyph_scissor(clip, context)
                        && self
                            .text
                            .prepare_icon(device, queue, text_slot, &icon, clip, context)
                    {
                        draws.push((groups.len(), PreparedDraw::Text(text_slot, scissor)));
                        text_slot += 1;
                    }
                }
                CompositeCommand::End => {
                    let (opacity, mask, clip, blur, fade_top, mask_extend_below) =
                        groups.pop().expect("balanced group plan");
                    let masked = mask.is_some();
                    let positioned = mask.unwrap_or(PositionedPanel {
                        panel: Panel {
                            rect: rect.0,
                            radius: 1.0,
                            transition: 0.0,
                            fill: [0.0; 4],
                            outline: [0.0; 4],
                            outline_width: 0.0,
                            opacity: 1.0,
                            shadow_softness: 0.0,
                            glass: 0.0,
                        },
                        geometry_scale: 1.0,
                    });
                    let p = positioned.panel;
                    let scale = positioned.geometry_scale;
                    let curve = self.curves.get_rect(
                        p.transition,
                        p.radius / scale,
                        p.rect[2] / scale,
                        p.rect[3] / scale,
                    );
                    let Some(mut uniform) =
                        PanelUniform::resolve_scaled(p, context, clip, &curve, scale)
                    else {
                        continue;
                    };
                    uniform.style[1] = opacity;
                    uniform.style[2] = if masked {
                        if mask_extend_below { 2.0 } else { 1.0 }
                    } else {
                        0.0
                    };
                    uniform.style[3] = blur;
                    uniform.set_group_top_fade(fade_top);
                    let depth = groups.len();
                    let Some(scissor) = uniform.scissor(context, masked && !mask_extend_below)
                    else {
                        continue;
                    };
                    if self
                        .group_slots
                        .get(group_slot)
                        .is_none_or(|s| s.depth != depth)
                    {
                        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("group uniform"),
                            contents: bytemuck::bytes_of(&uniform),
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        });
                        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("group source"),
                            layout: &self.layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: buffer.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(
                                        &self.targets[depth].view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                                },
                            ],
                        });
                        let slot = GroupSlot {
                            buffer,
                            bind,
                            snapshot: uniform,
                            depth,
                        };
                        if group_slot == self.group_slots.len() {
                            self.group_slots.push(slot);
                        } else {
                            self.group_slots[group_slot] = slot;
                        }
                    } else {
                        let slot = &mut self.group_slots[group_slot];
                        if slot.snapshot != uniform {
                            queue.write_buffer(&slot.buffer, 0, bytemuck::bytes_of(&uniform));
                            slot.snapshot = uniform;
                        }
                    }
                    draws.push((depth, PreparedDraw::Composite(group_slot, scissor)));
                    group_slot += 1;
                    own_background = false;
                }
            }
        }
        PreparedFrame {
            draws,
            text_slot,
            panel_slot,
            group_slot,
        }
    }

    fn encode_draws(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::TextureView,
        draws: &[(usize, PreparedDraw)],
        context: RenderContext,
    ) -> (usize, u64) {
        // Prepare everything first, then execute consecutive draws into the
        // same target in a single pass. Preserve painter order and group clears.
        let has_glass = draws
            .iter()
            .any(|(_, d)| matches!(d, PreparedDraw::Glass(..)));
        if has_glass && self.backdrop.is_none() {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("reusable local glass backdrop"),
                size: wgpu::Extent3d {
                    width: context.buffer.0,
                    height: context.buffer.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.backdrop = Some((texture, view));
            self.blur_target = Some(ColorTarget::new(
                device,
                self.format,
                context.buffer,
                "glass horizontal intermediate",
            ));
        }
        let mut passes = 0usize;
        let mut panel_pixels = 0u64;
        let mut cursor = 0;
        while cursor < draws.len() {
            let depth = draws[cursor].0;
            if let PreparedDraw::Glass(i, [x, y, w, h]) = draws[cursor].1 {
                let (texture, view) = self.backdrop.as_ref().expect("glass backdrop");
                // Copy only the affected rectangle plus a sampling margin.
                let [sx, sy] = context.raster_scale();
                // 24 texel Gaussian support on each axis plus lens displacement.
                // All samples consumed by the final pass lie inside this copy.
                let lens_pad = (20.0 * sx.max(sy)).ceil() as u32 + 3;
                let pad = lens_pad + 52;
                let [left, top, cw, ch] = glass_copy_rect([x, y, w, h], context.buffer, pad);
                let origin = wgpu::Origin3d {
                    x: left,
                    y: top,
                    z: 0,
                };
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.targets[depth - 1].texture,
                        mip_level: 0,
                        origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: cw,
                        height: ch,
                        depth_or_array_layers: 1,
                    },
                );
                let horizontal = self.blur_target.as_ref().expect("glass intermediate");
                let blur_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("glass blur source"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.panel_slots[i].uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                {
                    let [bx, by, bw, bh] =
                        glass_copy_rect([x, y, w, h], context.buffer, lens_pad + 24);
                    let mut pass = begin(encoder, &horizontal.view, wgpu::LoadOp::Load);
                    pass.set_scissor_rect(bx, by, bw, bh);
                    pass.set_pipeline(&self.blur_pipeline);
                    pass.set_bind_group(0, &blur_bind, &[]);
                    pass.draw(0..3, 0..1);
                }
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("glass backdrop source"),
                    layout: &self.glass_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.panel_slots[i].uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&horizontal.view),
                        },
                    ],
                });
                {
                    let mut pass =
                        begin(encoder, self.view(destination, depth), wgpu::LoadOp::Load);
                    pass.set_scissor_rect(x, y, w, h);
                    pass.set_pipeline(&self.glass_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.draw(0..3, 0..1);
                }
                passes += 2;
                panel_pixels += u64::from(w) * u64::from(h);
                cursor += 1;
                continue;
            }
            let clear = matches!(&draws[cursor].1, PreparedDraw::Clear);
            // Bound the lifetime of the encoder borrow to this one run.
            // A clear always starts a new run even at the same depth.
            let mut end = cursor + 1;
            while end < draws.len()
                && draws[end].0 == depth
                && !matches!(&draws[end].1, PreparedDraw::Clear | PreparedDraw::Glass(..))
            {
                end += 1;
            }
            {
                let mut p = begin(
                    encoder,
                    self.view(destination, depth),
                    if clear {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                );
                passes += 1;
                for (_, draw) in &draws[cursor..end] {
                    match *draw {
                        PreparedDraw::Clear => {}
                        PreparedDraw::Glass(..) => {
                            unreachable!("glass needs a separate backdrop pass")
                        }
                        PreparedDraw::Panel(i, [x, y, w, h]) => {
                            p.set_scissor_rect(x, y, w, h);
                            panel_pixels += u64::from(w) * u64::from(h);
                            self.panels.draw_one(&mut p, &self.panel_slots[i]);
                        }
                        PreparedDraw::Text(i, [x, y, w, h]) => {
                            p.set_scissor_rect(x, y, w, h);
                            self.text.draw(i, &mut p);
                        }
                        PreparedDraw::Composite(i, [x, y, w, h]) => {
                            p.set_scissor_rect(x, y, w, h);
                            panel_pixels += u64::from(w) * u64::from(h);
                            p.set_pipeline(&self.pipeline);
                            p.set_bind_group(0, &self.group_slots[i].bind, &[]);
                            p.draw(0..3, 0..1);
                        }
                    }
                }
            }
            cursor = end;
        }
        (passes, panel_pixels)
    }
    pub fn finish_text(&mut self) {
        self.text.finish(self.text_used);
    }
    fn view<'a>(
        &'a self,
        destination: &'a wgpu::TextureView,
        depth: usize,
    ) -> &'a wgpu::TextureView {
        if depth == 0 {
            destination
        } else {
            &self.targets[depth - 1].view
        }
    }
}
fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    super::composition::begin_color_pass(encoder, view, load, "group composition")
}
// Use inward rounding: a text or icon pixel may never straddle the
// protected header boundary, even when glyphon produces rounded vertices.
fn glyph_scissor(clip: Rect, context: RenderContext) -> Option<[u32; 4]> {
    let [x, y, w, h] = clip.0;
    let [sx, sy] = context.raster_scale();
    let left = ((x * sx).ceil() as u32).min(context.buffer.0);
    let top = ((y * sy).ceil() as u32).min(context.buffer.1);
    let right = (((x + w) * sx).floor() as u32).min(context.buffer.0);
    let bottom = (((y + h) * sy).floor() as u32).min(context.buffer.1);
    if right <= left || bottom <= top {
        return None;
    }
    Some([left, top, right - left, bottom - top])
}
fn glass_copy_rect([x, y, w, h]: [u32; 4], size: (u32, u32), pad: u32) -> [u32; 4] {
    let left = x.saturating_sub(pad);
    let top = y.saturating_sub(pad);
    let right = x.saturating_add(w).saturating_add(pad).min(size.0);
    let bottom = y.saturating_add(h).saturating_add(pad).min(size.1);
    [left, top, right - left, bottom - top]
}
#[cfg(test)]
mod glass_tests {
    use super::*;
    #[test]
    fn glyph_scissor_never_crosses_fractional_header() {
        let context = RenderContext::new(100, 100, 1.2, 1.2);
        let r = glyph_scissor(Rect([10.0, 43.2, 80.0, 50.0]), context).unwrap();
        assert_eq!(r[1], 52);
        assert_eq!(r[1] + r[3], 111);
        assert!(glyph_scissor(Rect([0.0, 0.0, 0.01, 0.01]), context).is_none());
    }
    #[test]
    fn snapshot_is_local_and_clamped() {
        assert_eq!(
            glass_copy_rect([5, 4, 50, 20], (100, 100), 10),
            [0, 0, 65, 34]
        );
        assert_eq!(
            glass_copy_rect([80, 90, 20, 10], (100, 100), 10),
            [70, 80, 30, 20]
        );
    }
}

#[test]
fn control_shader_is_valid_for_this_build() {
    use wgpu::naga::{
        ShaderStage,
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let (source, fragment) = CONTROL_SHADER;
    let module = wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap();
    let has_fragment = |name| {
        module
            .entry_points
            .iter()
            .any(|e| e.stage == ShaderStage::Fragment && e.name == name)
    };
    assert!(has_fragment(fragment));
    assert_eq!(has_fragment("fs_lab"), cfg!(feature = "lab"));
}

#[test]
fn all_shader_modules_validate() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    // lab_glass is a fragment appended to control_glass, not a standalone
    // module. Test both actual build variants independently of feature flags.
    for (name, source) in [
        ("glass", include_str!("../../assets/shaders/glass.wgsl")),
        ("panel", include_str!("../../assets/shaders/panel.wgsl")),
        ("group", include_str!("../../assets/shaders/group.wgsl")),
        (
            "control_blur",
            include_str!("../../assets/shaders/control_blur.wgsl"),
        ),
        (
            "control_glass",
            include_str!("../../assets/shaders/control_glass.wgsl"),
        ),
        (
            "mode_symbols",
            include_str!("../../assets/shaders/mode_symbols.wgsl"),
        ),
        (
            "transition",
            include_str!("../../assets/shaders/transition.wgsl"),
        ),
        (
            "lab_resolve",
            include_str!("../../assets/shaders/lab_resolve.wgsl"),
        ),
        (
            "lab_glass",
            concat!(
                include_str!("../../assets/shaders/control_glass.wgsl"),
                "\n",
                include_str!("../../assets/shaders/lab_glass.wgsl")
            ),
        ),
    ] {
        let module = wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
