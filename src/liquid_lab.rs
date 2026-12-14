//! Experimental bridge to upstream liquid-rust (MIT OR Apache-2.0).
//! Only the local, opaque Glass Lab uses this backend. No desktop capture.
use crate::renderer::{groups::GroupRenderer,hierarchy::LayerNode,scale::RenderContext};
use liquid_rust::{Frame,Glass,GlassId,Material,Rect,Renderer,Scene};

// Keep the upstream optical shader intact. Tune only its public material.
fn material(bypass:bool,level:u8)->Material{
    if bypass{return Material::identity();}
    let (refraction,depth)=match level{1=>(0.7,30.0),2=>(0.85,36.0),_=>(1.0,44.0)};
    Material{refraction,depth,frost:0.0,..Material::clear()}
}

pub(crate) struct LiquidLab{
    renderer:Renderer,
    scene:Scene,
    lens:GlassId,
    content:Option<(wgpu::Texture,wgpu::TextureView)>,
    cache_key:Option<((u32,u32),bool,u8)>,
    format:wgpu::TextureFormat,
}

impl LiquidLab{
    pub(crate) fn new(device:&wgpu::Device,format:wgpu::TextureFormat)->Self{
        let mut scene=Scene::new();
        // Our Wayland host owns dragging. Avoid introducing a second motion
        // engine while comparing the actual optical material.
        scene.physics=false;
        let lens=scene.add(Glass::new(Rect::new(310.0,145.0,240.0,96.0)).material(material(false,3)));
        scene.update(0.0);
        Self{renderer:Renderer::new(device,format),scene,lens,content:None,cache_key:None,format}
    }

    pub(crate) fn encode(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,
        encoder:&mut wgpu::CommandEncoder,target:&wgpu::TextureView,
        host:&mut GroupRenderer,background:&LayerNode,context:RenderContext,
        pos:[f32;2],bypass:bool,level:u8){
        let size=context.buffer;
        if self.content.is_none()||self.cache_key.map(|k|k.0)!=Some(size){
            let texture=device.create_texture(&wgpu::TextureDescriptor{
                label:Some("liquid-rust lab content"),
                size:wgpu::Extent3d{width:size.0,height:size.1,depth_or_array_layers:1},
                mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,
                format:self.format,usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats:&[],
            });
            let view=texture.create_view(&Default::default());
            self.content=Some((texture,view));
            self.cache_key=None;
        }
        let (_,content)=self.content.as_ref().unwrap();
        let key=(size,bypass,level);
        let changed=self.cache_key!=Some(key);
        if changed{
            // The footer changes when Space toggles the comparison.
            // Moving the lens alone never rebuilds the background.
            host.encode(device,queue,encoder,content,background,context);
        }
        self.scene.place(self.lens,Rect::new(pos[0],pos[1],240.0,96.0));
        self.scene.set_material(self.lens,material(bypass,level));
        self.scene.update(0.0);
        self.renderer.render(device,queue,encoder,&Frame{
            content,target,size,scale:context.raster_scale()[0],content_changed:changed,
        },&self.scene);
        self.cache_key=Some(key);
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn lab_uses_upstream_clear_with_no_frost(){
        let m=material(false,3);
        assert_eq!(m.frost,0.0);
        assert_eq!(m.refraction,1.0);
        assert_eq!(m.depth,44.0);
        assert_eq!(material(false,1).refraction,Material::clear().refraction);
        assert!(material(false,2).refraction<m.refraction);
        assert_eq!(material(true,3),Material::identity());
    }
}
