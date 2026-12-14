//! Opt-in independent panel backend for future settings windows.
//! Not constructed by the launcher. Each prepared panel owns its uniform
//! buffer, so multiple draws in a single submission cannot overwrite data.
#![allow(dead_code)]
use super::{
    hierarchy::{LayerNode, Rect},
    scale::RenderContext,
};
use crate::geometry::{Curve, PLANES};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub rect: [f32; 4],
    pub radius: f32,
    pub transition: f32,
    pub fill: [f32; 4],
    pub outline: [f32; 4],
    pub outline_width: f32,
    pub opacity: f32,
    /// Positive values render a soft silhouette instead of a solid plate.
    pub shadow_softness: f32,
    /// Opt-in analytic glass lighting; zero preserves the ordinary panel material.
    pub glass: f32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct PanelUniform {
    rect: [f32; 4],
    raster: [f32; 4],
    panel: [f32; 4],
    fill: [f32; 4],
    outline: [f32; 4],
    pub(super) style: [f32; 4],
    clip: [f32; 4],
    planes: [[f32; 4]; PLANES],
}
impl PanelUniform {
    // Group composition does not use panel glass strength. Reuse that
    // uniform lane for a logical-pixel edge fade without changing ABI.
    pub(super) fn set_group_top_fade(&mut self, fade: f32) {
        self.raster[2] = fade.max(0.0);
    }
    /// Conservative physical coverage. Include AA and the complete soft
    /// shadow support, then intersect with the inherited logical clip.
    /// Full-target triangles are safe only when raster work is scissored.
    pub(super) fn scissor(&self, context: RenderContext, limit_to_panel: bool) -> Option<[u32; 4]> {
        let [sx, sy] = context.raster_scale();
        let clip = Rect(self.clip);
        let area = if limit_to_panel {
            let [x, y, w, h] = self.rect;
            let pad = self.style[3].max(0.0) + 2.0 / sx.min(sy);
            clip.intersect(Rect([x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad]))?
        } else {
            clip
        };
        let [x, y, w, h] = area.0;
        let x0 = ((x * sx).floor() as u32).min(context.buffer.0);
        let y0 = ((y * sy).floor() as u32).min(context.buffer.1);
        let x1 = (((x + w) * sx).ceil() as u32).min(context.buffer.0);
        let y1 = (((y + h) * sy).ceil() as u32).min(context.buffer.1);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some([x0, y0, x1 - x0, y1 - y0])
    }
    fn resolve(panel: Panel, context: RenderContext) -> Option<Self> {
        Self::resolve_clipped(
            panel,
            context,
            Rect([0.0, 0.0, context.logical.0 as f32, context.logical.1 as f32]),
        )
    }
    pub(super) fn resolve_clipped(
        panel: Panel,
        context: RenderContext,
        clip: Rect,
    ) -> Option<Self> {
        if !panel.rect.iter().all(|v| v.is_finite()) || panel.rect[2] < 1.0 || panel.rect[3] < 1.0 {
            return None;
        }
        let curve = Curve::for_rect(panel.transition, panel.radius, panel.rect[2], panel.rect[3]);
        Self::resolve_with_curve(panel, context, clip, &curve)
    }
    pub(super) fn resolve_with_curve(
        panel: Panel,
        context: RenderContext,
        clip: Rect,
        curve: &Curve,
    ) -> Option<Self> {
        if !panel.rect.iter().all(|v| v.is_finite()) || panel.rect[2] < 1.0 || panel.rect[3] < 1.0 {
            return None;
        }
        Self::resolve_scaled(panel, context, clip, curve, 1.0)
    }
    pub(super) fn resolve_scaled(
        panel: Panel,
        context: RenderContext,
        clip: Rect,
        curve: &Curve,
        scale: f32,
    ) -> Option<Self> {
        if !Rect(panel.rect).valid() || !clip.valid() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let [_, _, w, h] = panel.rect;
        let (hw, hh, r) = curve.rect_panel(w / scale, h / scale);
        let (hw, hh, r) = (hw * scale, hh * scale, r * scale);
        let [sx, sy] = context.raster_scale();
        Some(Self {
            rect: panel.rect,
            raster: [sx, sy, panel.glass.clamp(0.0, 1.0), scale],
            panel: [hw, hh, r, curve.span],
            fill: panel.fill,
            outline: panel.outline,
            style: [
                panel.outline_width,
                panel.opacity,
                0.0,
                panel.shadow_softness.max(0.0),
            ],
            clip: clip.0,
            planes: curve.planes,
        })
    }
}

pub struct PreparedPanel {
    pub(super) uniform: wgpu::Buffer,
    snapshot: PanelUniform,
    bind_group: wgpu::BindGroup,
}
pub struct PanelRenderer {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}
impl PanelRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("positioned panels"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../assets/shaders/panel.wgsl").into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("panel layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("panel pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("panel pipeline"),
            layout: Some(&pipeline_layout),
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
        Self { layout, pipeline }
    }

    pub fn prepare(
        &self,
        device: &wgpu::Device,
        panel: Panel,
        context: RenderContext,
    ) -> Option<PreparedPanel> {
        let uniform = PanelUniform::resolve(panel, context)?;
        Some(self.prepare_uniform(device, uniform))
    }

    pub(super) fn prepare_uniform(
        &self,
        device: &wgpu::Device,
        uniform: PanelUniform,
    ) -> PreparedPanel {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("panel uniform"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("panel binding"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        PreparedPanel {
            uniform: buffer,
            snapshot: uniform,
            bind_group,
        }
    }

    pub(super) fn update_uniform(
        &self,
        queue: &wgpu::Queue,
        prepared: &mut PreparedPanel,
        uniform: PanelUniform,
    ) {
        if prepared.snapshot != uniform {
            queue.write_buffer(&prepared.uniform, 0, bytemuck::bytes_of(&uniform));
            prepared.snapshot = uniform;
        }
    }
    pub fn prepare_tree(
        &self,
        device: &wgpu::Device,
        root: &LayerNode,
        context: RenderContext,
    ) -> Vec<PreparedPanel> {
        let target = Rect([0.0, 0.0, context.logical.0 as f32, context.logical.1 as f32]);
        let mut out = Vec::new();
        root.visit(target, &mut |panel, clip| {
            if let Some(u) = PanelUniform::resolve_clipped(panel, context, clip) {
                out.push(self.prepare_uniform(device, u));
            }
        });
        out
    }

    /// Reuse bindings by ordered command slot. Only changed uniform bytes
    /// are uploaded; obsolete slots are released after a smaller scene.
    pub fn update_tree(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        root: &LayerNode,
        context: RenderContext,
        prepared: &mut Vec<PreparedPanel>,
    ) {
        let target = Rect([0.0, 0.0, context.logical.0 as f32, context.logical.1 as f32]);
        let mut index = 0;
        root.visit(target, &mut |panel, clip| {
            let Some(u) = PanelUniform::resolve_clipped(panel, context, clip) else {
                return;
            };
            if let Some(old) = prepared.get_mut(index) {
                if old.snapshot != u {
                    queue.write_buffer(&old.uniform, 0, bytemuck::bytes_of(&u));
                    old.snapshot = u;
                }
            } else {
                prepared.push(self.prepare_uniform(device, u));
            }
            index += 1;
        });
        prepared.truncate(index);
    }

    pub(super) fn draw_one(&self, pass: &mut wgpu::RenderPass<'_>, panel: &PreparedPanel) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &panel.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Caller supplies a full-target viewport/scissor. Slice order is back to front.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, panels: &[PreparedPanel]) {
        pass.set_pipeline(&self.pipeline);
        for panel in panels {
            pass.set_bind_group(0, &panel.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> Panel {
        Panel {
            rect: [20.0, 40.0, 220.0, 400.0],
            radius: 27.0,
            transition: 1.0,
            fill: [0.02, 0.02, 0.02, 0.3],
            outline: [1.0, 1.0, 1.0, 0.35],
            outline_width: 0.9,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        }
    }
    #[test]
    fn geometry_is_independent_of_target_scale_and_position() {
        let p = panel();
        let a = PanelUniform::resolve(p, RenderContext::new(900, 600, 1.0, 1.0)).unwrap();
        let mut moved = p;
        moved.rect[0] = 300.0;
        let b = PanelUniform::resolve(moved, RenderContext::new(900, 600, 1.4, 1.4)).unwrap();
        assert_eq!(a.panel, b.panel);
        assert_eq!(a.planes, b.planes);
        assert_eq!(b.rect[0], 300.0);
        assert_eq!(b.raster[0], 1.4);
    }
    #[test]
    fn rejects_invalid_bounds() {
        let mut p = panel();
        p.rect[2] = 0.0;
        assert!(PanelUniform::resolve(p, RenderContext::new(900, 600, 1.0, 1.0)).is_none());
    }
    #[test]
    fn glass_material_is_opt_in_and_scale_aware() {
        let mut p = panel();
        let context = RenderContext::new(900, 600, 1.2, 1.2);
        let plain = PanelUniform::resolve(p, context).unwrap();
        assert_eq!(plain.raster[2], 0.0);
        p.glass = 0.8;
        let glass = PanelUniform::resolve(p, context).unwrap();
        assert_eq!(glass.raster[2], 0.8);
        assert_eq!(plain.rect, glass.rect);
        assert_eq!(plain.planes, glass.planes);
    }
    #[test]
    fn uniform_layout_matches_wgsl() {
        assert_eq!(std::mem::size_of::<PanelUniform>(), (7 + PLANES) * 16);
    }
}

#[cfg(test)]
mod scaled_tests {
    use super::*;
    #[test]
    fn scaled_compact_keeps_local_contour() {
        let p = Panel {
            rect: [0.0, 0.0, 580.0, 54.0],
            radius: 27.0,
            transition: 1.0,
            fill: [1.0; 4],
            outline: [0.0; 4],
            outline_width: 0.9,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        };
        let c = RenderContext::new(2000, 1000, 1.2, 1.2);
        let clip = Rect([0.0, 0.0, 2000.0, 1000.0]);
        let curve = Curve::for_height(1.0, 27.0, 54.0);
        let a = PanelUniform::resolve_scaled(p, c, clip, &curve, 1.0).unwrap();
        let mut b = p;
        b.rect = b.rect.map(|x| x * 2.0);
        b.radius *= 2.0;
        b.outline_width *= 2.0;
        let b = PanelUniform::resolve_scaled(b, c, clip, &curve, 2.0).unwrap();
        assert_eq!(a.planes, b.planes);
        assert_eq!(a.panel[2] * 2.0, b.panel[2]);
        assert_eq!(a.panel[3], b.panel[3]);
    }
}

#[cfg(test)]
mod scissor_tests {
    use super::*;
    #[test]
    fn bounds_include_shadow_and_clip() {
        let c = RenderContext::new(2800, 1200, 1.2, 1.2);
        let p = Panel {
            rect: [100.0, 100.0, 40.0, 20.0],
            radius: 8.0,
            transition: 0.0,
            fill: [1.0; 4],
            outline: [0.0; 4],
            outline_width: 0.0,
            opacity: 1.0,
            shadow_softness: 10.0,
            glass: 0.0,
        };
        let u = PanelUniform::resolve(p, c).unwrap();
        let [x, y, w, h] = u.scissor(c, true).unwrap();
        assert!(x <= 108 && y <= 108 && x + w >= 180 && y + h >= 156);
        assert!(w < 100 && h < 100);
        let u = PanelUniform::resolve_clipped(p, c, Rect([110.0, 110.0, 10.0, 10.0])).unwrap();
        assert_eq!(u.scissor(c, true), Some([132, 132, 12, 12]));
        let u = PanelUniform::resolve_clipped(p, c, Rect([500.0, 500.0, 10.0, 10.0])).unwrap();
        assert!(u.scissor(c, true).is_none());
    }
}
