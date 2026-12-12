//! Shared font system/atlas; separate prepared renderer per ordered text draw.
use glyphon::{Attrs,Buffer,Cache,Color,CustomGlyph,Family,FontSystem,Metrics,Resolution,Shaping,SwashCache,TextArea,TextAtlas,TextBounds,TextRenderer,Viewport};
use super::{hierarchy::{Label,Rect,SceneIcon},scale::RenderContext};
pub struct SceneText {
    fonts:FontSystem,swash:SwashCache,atlas:TextAtlas,viewport:Viewport,
    slots:Vec<TextRenderer>,
    shapes:Vec<(String,[u32;4],Buffer)>,
    icons:super::IconCache,
}
impl SceneText {
    pub fn new(device:&wgpu::Device,queue:&wgpu::Queue,format:wgpu::TextureFormat)->Self {
        let mut fonts=FontSystem::new();
        fonts.db_mut().load_font_data(include_bytes!("../../assets/fonts/Inter-Bold.ttf").to_vec());
        let cache=Cache::new(device);
        Self{fonts,swash:SwashCache::new(),atlas:TextAtlas::new(device,queue,&cache,format),
            viewport:Viewport::new(device,&cache),slots:Vec::new(),shapes:Vec::new(),icons:super::IconCache::default()}
    }
    pub fn start(&mut self,queue:&wgpu::Queue,context:RenderContext) {
        self.viewport.update(queue,Resolution{width:context.buffer.0,height:context.buffer.1});
    }
    pub fn prepare(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,index:usize,label:&Label,clip:Rect,context:RenderContext)->bool {
        let Some(bounds)=label.rect.intersect(clip) else {return false;};
        let [x,y,w,h]=label.rect.0;
        if w<=0.0 || h<=0.0 || label.font_size<=0.0 {return false;}
        let [sx,sy]=context.raster_scale();
        let [bx,by,bw,bh]=bounds.0;
        let key=[w.to_bits(),h.to_bits(),label.font_size.to_bits(),u32::from(label.align_right)];
        while self.slots.len()<=index {
            self.slots.push(TextRenderer::new(&mut self.atlas,device,wgpu::MultisampleState::default(),None));
            self.shapes.push((String::new(),[0;4],Buffer::new(&mut self.fonts,Metrics::new(16.0,22.0))));
        }
        let (cached_text,cached_key,buffer)=&mut self.shapes[index];
        if *cached_key!=key || *cached_text!=label.text {
            *buffer=Buffer::new(&mut self.fonts,Metrics::new(label.font_size,label.font_size*1.35));
            buffer.set_size(Some(w),Some(h));
            buffer.set_text(&label.text,&Attrs::new().family(Family::Name("Inter")).weight(glyphon::cosmic_text::Weight::MEDIUM),Shaping::Advanced,if label.align_right{Some(glyphon::cosmic_text::Align::Right)}else{None});
            buffer.shape_until_scroll(&mut self.fonts,false);
            *cached_key=key;
            cached_text.clone_from(&label.text);
        }
        let [red,green,blue,alpha]=label.color;
        let area=TextArea{buffer:&*buffer,left:x*sx,top:y*sy,scale:sy,
            bounds:TextBounds{left:(bx*sx).ceil() as i32,top:(by*sy).ceil() as i32,
                right:((bx+bw)*sx).floor() as i32,bottom:((by+bh)*sy).floor() as i32},
            default_color:Color::rgba(red,green,blue,alpha),custom_glyphs:&[]};
        match self.slots[index].prepare_with_custom(device,queue,&mut self.fonts,&mut self.atlas,&self.viewport,[area],&mut self.swash,|_|None) {
            Ok(())=>true,Err(e)=>{eprintln!("scene text prepare: {e:?}");false}
        }
    }
    pub fn prepare_icon(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,index:usize,icon:&SceneIcon,clip:Rect,context:RenderContext)->bool {
        let Some(bounds)=icon.rect.intersect(clip) else {return false;};
        let Some(base)=self.icons.id(&icon.name) else {return false;};
        let [x,y,w,h]=icon.rect.0;
        if w<=0.0 || h<=0.0 || w>256.0 || h>256.0 {return false;}
        let [sx,sy]=context.raster_scale();
        let [bx,by,bw,bh]=bounds.0;
        while self.slots.len()<=index {
            self.slots.push(TextRenderer::new(&mut self.atlas,device,wgpu::MultisampleState::default(),None));
            self.shapes.push((String::new(),[0;4],Buffer::new(&mut self.fonts,Metrics::new(16.0,22.0))));
        }
        let empty=Buffer::new(&mut self.fonts,Metrics::new(16.0,22.0));
        let glyph=[CustomGlyph{id:super::IconCache::compose(base,icon.opacity),left:0.0,top:0.0,
            width:w*sx/sy,height:h,color:None,snap_to_physical_pixel:true,metadata:0}];
        let area=TextArea{buffer:&empty,left:x*sx,top:y*sy,scale:sy,
            bounds:TextBounds{left:(bx*sx).ceil() as i32,top:(by*sy).ceil() as i32,
                right:((bx+bw)*sx).floor() as i32,bottom:((by+bh)*sy).floor() as i32},
            default_color:Color::rgba(255,255,255,255),custom_glyphs:&glyph};
        let icons=&self.icons;
        match self.slots[index].prepare_with_custom(device,queue,&mut self.fonts,&mut self.atlas,&self.viewport,[area],&mut self.swash,|req|icons.rasterize(req)) {
            Ok(())=>true,Err(e)=>{eprintln!("scene icon prepare: {e:?}");false}
        }
    }
    pub fn draw(&self,index:usize,pass:&mut wgpu::RenderPass<'_>) {
        if let Err(e)=self.slots[index].render(&self.atlas,&self.viewport,pass) {eprintln!("scene text render: {e:?}");}
    }
    pub fn finish(&mut self,used:usize) {self.slots.truncate(used);self.shapes.truncate(used);self.atlas.trim();}
}
