//! Isolated composition of positioned panels. The legacy launcher does not
//! instantiate this backend. One reusable texture per simultaneous group depth.
#![allow(dead_code)]
use super::{hierarchy::{CompositeCommand,LayerNode,PositionedPanel,Rect},panels::{Panel,PanelRenderer,PanelUniform},scale::RenderContext};
use wgpu::util::DeviceExt;

struct Target { _texture:wgpu::Texture, view:wgpu::TextureView }
struct GroupSlot {buffer:wgpu::Buffer,bind:wgpu::BindGroup,snapshot:PanelUniform,depth:usize}
pub struct GroupRenderer {
    panels:PanelRenderer,
    text:super::scene_text::SceneText,
    layout:wgpu::BindGroupLayout,
    pipeline:wgpu::RenderPipeline,
    format:wgpu::TextureFormat,
    size:(u32,u32),
    targets:Vec<Target>,
    text_used:usize,
    panel_slots:Vec<super::panels::PreparedPanel>,
    curves:super::resources::CurveCache,
    group_slots:Vec<GroupSlot>,
}
impl GroupRenderer {
    pub fn new(device:&wgpu::Device,queue:&wgpu::Queue,format:wgpu::TextureFormat)->Self {
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label:Some("isolated groups"),
            source:wgpu::ShaderSource::Wgsl(include_str!("../../assets/shaders/group.wgsl").into()),
        });
        let layout=device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label:Some("group layout"),
            entries:&[
                wgpu::BindGroupLayoutEntry {
                    binding:0,visibility:wgpu::ShaderStages::FRAGMENT,
                    ty:wgpu::BindingType::Buffer {ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:None},count:None
                },
                wgpu::BindGroupLayoutEntry {
                    binding:1,visibility:wgpu::ShaderStages::FRAGMENT,
                    ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},
                        view_dimension:wgpu::TextureViewDimension::D2,multisampled:false},count:None
                },
            ],
        });
        let pl=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label:Some("group pipeline layout"),bind_group_layouts:&[Some(&layout)],immediate_size:0,
        });
        let pipeline=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label:Some("group pipeline"),layout:Some(&pl),
            vertex:wgpu::VertexState {module:&shader,entry_point:Some("vs_main"),buffers:&[],compilation_options:Default::default()},
            fragment:Some(wgpu::FragmentState {module:&shader,entry_point:Some("fs_main"),
                targets:&[Some(wgpu::ColorTargetState {format,blend:Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask:wgpu::ColorWrites::ALL})],compilation_options:Default::default()}),
            primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview_mask:None,cache:None,
        });
        Self{panels:PanelRenderer::new(device,format),text:super::scene_text::SceneText::new(device,queue,format),layout,pipeline,format,size:(0,0),targets:Vec::new(),text_used:0,panel_slots:Vec::new(),curves:super::resources::CurveCache::default(),group_slots:Vec::new()}
    }
    fn ensure_targets(&mut self,device:&wgpu::Device,size:(u32,u32),depth:usize) {
        if self.size!=size {self.targets.clear();self.group_slots.clear();self.size=size;}
        // Retain targets at the high-water depth until a resize; slots may reference them.
        while self.targets.len()<depth {
            let texture=device.create_texture(&wgpu::TextureDescriptor {
                label:Some("isolated group target"),
                size:wgpu::Extent3d {width:size.0,height:size.1,depth_or_array_layers:1},
                mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:self.format,
                usage:wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats:&[],
            });
            let view=texture.create_view(&Default::default());
            self.targets.push(Target{_texture:texture,view});
        }
    }
    /// Clear and encode the entire tree. The caller owns submission/present.
    pub fn encode(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,encoder:&mut wgpu::CommandEncoder,
                  destination:&wgpu::TextureView,root:&LayerNode,context:RenderContext) {
        let rect=Rect([0.0,0.0,context.logical.0 as f32,context.logical.1 as f32]);
        let commands=root.composition(rect);
        let mut depth=0usize;
        let mut max_depth=0usize;
        for c in &commands {
            match c {
                CompositeCommand::Begin{..}=>{depth+=1;max_depth=max_depth.max(depth);}
                CompositeCommand::End=>depth-=1,
                _=>{}
            }
        }
        self.ensure_targets(device,context.buffer,max_depth);
        clear(encoder,destination);
        let mut groups:Vec<(f32,Option<PositionedPanel>,Rect)>=Vec::new();
        let mut own_background=false;
        self.text.start(queue,context);
        let mut text_slot=0;
        let mut panel_slot=0;
        let mut group_slot=0;
        for command in commands {
            match command {
                CompositeCommand::Begin{opacity,mask,clip}=>{
                    clear(encoder,&self.targets[groups.len()].view);
                    groups.push((opacity,mask,clip));
                    own_background=mask.is_some();
                }
                CompositeCommand::Draw(positioned,clip)=>{
                    let panel=positioned.panel;
                    let scale=positioned.geometry_scale;
                    let curve=self.curves.get(panel.transition,panel.radius/scale,panel.rect[3]/scale);
                    if let Some(mut uniform)=PanelUniform::resolve_scaled(panel,context,clip,&curve,scale) {
                        // The isolated parent applies its coverage once at End.
                        // Its own fill must not be multiplied by that coverage twice.
                        if groups.last().is_some_and(|(_,mask,_)| mask.is_some_and(|m:PositionedPanel|m.panel.rect==panel.rect)) {
                            // Only the first draw of the group is its own background (see flag below).
                            if own_background {uniform.style[2]=1.0;}
                        }
                        own_background=false;
                        if let Some(slot)=self.panel_slots.get_mut(panel_slot) {self.panels.update_uniform(queue,slot,uniform);}
                        else {self.panel_slots.push(self.panels.prepare_uniform(device,uniform));}
                        let view=self.view(destination,groups.len());
                        let mut pass=begin(encoder,view,wgpu::LoadOp::Load);
                        self.panels.draw_one(&mut pass,&self.panel_slots[panel_slot]);
                        panel_slot+=1;
                    }
                }
                CompositeCommand::Text(label,clip)=>{
                    if self.text.prepare(device,queue,text_slot,&label,clip,context) {
                        let view=self.view(destination,groups.len());
                        let mut pass=begin(encoder,view,wgpu::LoadOp::Load);
                        self.text.draw(text_slot,&mut pass);
                        text_slot+=1;
                    }
                }
                CompositeCommand::Icon(icon,clip)=>{
                    if self.text.prepare_icon(device,queue,text_slot,&icon,clip,context) {
                        let view=self.view(destination,groups.len());
                        let mut pass=begin(encoder,view,wgpu::LoadOp::Load);
                        self.text.draw(text_slot,&mut pass);text_slot+=1;
                    }
                }
                CompositeCommand::End=>{
                    let (opacity,mask,clip)=groups.pop().expect("balanced group plan");
                    let masked=mask.is_some();
                    let positioned=mask.unwrap_or(PositionedPanel{panel:Panel{rect:rect.0,radius:1.0,transition:0.0,
                        fill:[0.0;4],outline:[0.0;4],outline_width:0.0,opacity:1.0},geometry_scale:1.0});
                    let p=positioned.panel;let scale=positioned.geometry_scale;
                    let curve=self.curves.get(p.transition,p.radius/scale,p.rect[3]/scale);
                    let Some(mut uniform)=PanelUniform::resolve_scaled(p,context,clip,&curve,scale) else {continue;};
                    uniform.style[1]=opacity;
                    uniform.style[2]=if masked {1.0}else{0.0};
                    let depth=groups.len();
                    if self.group_slots.get(group_slot).is_none_or(|s|s.depth!=depth) {
                        let buffer=device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label:Some("group uniform"),contents:bytemuck::bytes_of(&uniform),
                            usage:wgpu::BufferUsages::UNIFORM|wgpu::BufferUsages::COPY_DST,
                        });
                        let bind=device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label:Some("group source"),layout:&self.layout,entries:&[
                                wgpu::BindGroupEntry{binding:0,resource:buffer.as_entire_binding()},
                                wgpu::BindGroupEntry{binding:1,resource:wgpu::BindingResource::TextureView(&self.targets[depth].view)},
                            ],
                        });
                        let slot=GroupSlot{buffer,bind,snapshot:uniform,depth};
                        if group_slot==self.group_slots.len(){self.group_slots.push(slot);}else{self.group_slots[group_slot]=slot;}
                    } else {
                        let slot=&mut self.group_slots[group_slot];
                        if slot.snapshot!=uniform {queue.write_buffer(&slot.buffer,0,bytemuck::bytes_of(&uniform));slot.snapshot=uniform;}
                    }
                    let view=self.view(destination,groups.len());
                    let mut pass=begin(encoder,view,wgpu::LoadOp::Load);
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0,&self.group_slots[group_slot].bind,&[]);
                    pass.draw(0..3,0..1);
                    group_slot+=1;
                    own_background=false;
                }
            }
        }
        self.text_used=text_slot;
        self.panel_slots.truncate(panel_slot);
        self.group_slots.truncate(group_slot);
    }
    pub fn finish_text(&mut self) {self.text.finish(self.text_used);}
    fn view<'a>(&'a self,destination:&'a wgpu::TextureView,depth:usize)->&'a wgpu::TextureView {
        if depth==0 {destination}else{&self.targets[depth-1].view}
    }
}
fn begin<'a>(encoder:&'a mut wgpu::CommandEncoder,view:&wgpu::TextureView,load:wgpu::LoadOp<wgpu::Color>)->wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label:Some("group composition"),
        color_attachments:&[Some(wgpu::RenderPassColorAttachment {
            view,resolve_target:None,depth_slice:None,
            ops:wgpu::Operations{load,store:wgpu::StoreOp::Store},
        })],
        depth_stencil_attachment:None,timestamp_writes:None,occlusion_query_set:None,multiview_mask:None,
    })
}
fn clear(encoder:&mut wgpu::CommandEncoder,view:&wgpu::TextureView) {
    drop(begin(encoder,view,wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)));
}
