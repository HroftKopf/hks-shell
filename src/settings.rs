//! Settings layout and interaction, in logical coordinates.
//! Shared by the xdg-shell host and layout tests; no Wayland or GPU ownership.
use crate::renderer::{hierarchy::{Label,LayerNode,Rect,SceneIcon},layout::{horizontal_split,vertical_rows},panels::Panel};

const SIDEBAR:f32=200.0;
const PADDING:f32=12.0;
const GAP:f32=12.0;
const FG:[u8;4]=[34,48,57,255];
const SECONDARY:[u8;4]=[75,94,105,255];
const ACCENT:[f32;4]=[57.0/255.0,111.0/255.0,200.0/255.0,1.0];
pub const MINIMUM:[u32;2]=[680,420];

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Page {General,Launcher,Appearance,Language,About}
const PAGES:[Page;5]=[Page::General,Page::Launcher,Page::Appearance,Page::Language,Page::About];
impl Page {
    fn title(self)->&'static str {match self{Self::General=>"General",Self::Launcher=>"Launcher",Self::Appearance=>"Appearance",Self::Language=>"Language",Self::About=>"About"}}
    fn icon(self)->&'static str {match self{Self::General=>"preferences-system",Self::Launcher=>"system-search",Self::Appearance=>"preferences-desktop-theme",Self::Language=>"preferences-desktop-locale",Self::About=>"help-about"}}
    fn next(self,back:bool)->Self{let i=PAGES.iter().position(|p|*p==self).unwrap_or(0);PAGES[(i+if back{PAGES.len()-1}else{1})%PAGES.len()]}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Hit {Category(Page),Close,OpenConfig}
pub struct Settings {
    page:Page,
    hover:Option<Hit>,
    status:Option<String>,
    config:crate::config::Config,
}
impl Default for Settings {
    fn default()->Self {Self{page:Page::General,hover:None,status:None,config:crate::config::Config::load()}}
}

fn layout(size:[u32;2])->Option<crate::renderer::layout::SplitLayout>{
    horizontal_split(size.map(|x|x as f32),PADDING,GAP,SIDEBAR,260.0)
}
pub fn panels(size:[u32;2])->Vec<Rect>{
    layout(size).map(|l|vec![l.sidebar,l.content]).unwrap_or_default()
}
fn contains(rect:Rect,p:[f64;2])->bool{
    let [x,y,w,h]=rect.0;let [px,py]=p.map(|v|v as f32);
    px>=x && px<x+w && py>=y && py<y+h
}
fn category_rows(side:Rect)->Vec<Rect>{
    let [x,y,w,h]=side.0;
    vertical_rows(Rect([x,y+60.0,w,h-60.0]),10.0,38.0,5.0,PAGES.len())
}
fn close_rect(content:Rect)->Rect{
    let [x,y,w,_]=content.0;Rect([x+w-48.0,y+14.0,34.0,34.0])
}
fn config_rect(content:Rect)->Rect{
    let [x,y,_,_]=content.0;Rect([x+22.0,y+228.0,176.0,38.0])
}
fn hit(size:[u32;2],page:Page,p:[f64;2])->Option<Hit>{
    let l=layout(size)?;
    if contains(close_rect(l.content),p){return Some(Hit::Close);}
    if page==Page::General && contains(config_rect(l.content),p){return Some(Hit::OpenConfig);}
    category_rows(l.sidebar).into_iter().zip(PAGES).find_map(|(r,page)|contains(r,p).then_some(Hit::Category(page)))
}
impl Settings {
    pub fn pointer(&mut self,size:[u32;2],p:Option<[f64;2]>)->bool{
        let next=p.and_then(|p|hit(size,self.page,p));let changed=next!=self.hover;self.hover=next;changed
    }
    pub fn clickable(&self)->bool {self.hover.is_some()}
    pub fn navigate(&mut self,back:bool){self.page=self.page.next(back);self.hover=None;self.status=None;}
    /// Returns true only for the close action.
    pub fn activate(&mut self,size:[u32;2],p:[f64;2])->bool{
        match hit(size,self.page,p){
            Some(Hit::Close)=>return true,
            Some(Hit::Category(page))=>{self.page=page;self.status=None;self.config=crate::config::Config::load();}
            Some(Hit::OpenConfig)=>self.open_config(),
            None=>{}
        }
        self.pointer(size,Some(p));false
    }
    fn open_config(&mut self){
        let Some(path)=crate::config::path() else {self.status=Some("Configuration path is unavailable.".into());return;};
        if !path.is_file(){self.status=Some("No configuration file yet; built-in defaults are active.".into());return;}
        match std::process::Command::new("xdg-open").arg(&path).stdin(std::process::Stdio::null()).spawn(){
            Ok(child)=>{crate::reap::reap(child);self.status=Some("Opened the configuration file.".into());}
            Err(err)=>self.status=Some(format!("Could not open configuration: {err}")),
        }
    }

    pub fn scene(&self,size:[u32;2],blur:bool)->LayerNode{
        let Some(l)=layout(size) else{return LayerNode::default();};
        let alpha=if blur{0.82}else{1.0};
        let mut sidebar=glass(l.sidebar,alpha);
        let [sx,sy,sw,_]=l.sidebar.0;
        sidebar.children.push(label([sx+20.0,sy+19.0,sw-40.0,32.0],"Settings",21.0,FG));
        for (r,page) in category_rows(l.sidebar).into_iter().zip(PAGES){
            let selected=page==self.page;
            let [x,y,w,h]=r.0;
            let mut item=LayerNode::default();
            if selected || self.hover==Some(Hit::Category(page)){
                item.panel=Some(plate(r,12.0,if selected{ACCENT}else{[0.28,0.34,0.39,0.12]}));
            }
            item.children.push(LayerNode{icon:Some(SceneIcon{name:page.icon().into(),rect:Rect([x+10.0,y+9.0,20.0,20.0]),opacity:1.0}),..Default::default()});
            item.children.push(label([x+39.0,y+9.0,w-46.0,h-8.0],page.title(),15.0,if selected{[255;4]}else{FG}));
            sidebar.children.push(item);
        }
        let mut content=glass(l.content,alpha);
        let [x,y,w,h]=l.content.0;
        content.children.push(label([x+22.0,y+18.0,w-90.0,38.0],self.page.title(),25.0,FG));
        let close=close_rect(l.content);let [cx,cy,cw,_]=close.0;
        content.children.push(LayerNode{panel:Some(plate(close,12.0,if self.hover==Some(Hit::Close){[0.28,0.34,0.39,0.20]}else{[0.28,0.34,0.39,0.08]})),..Default::default()});
        content.children.push(label([cx+10.0,cy+4.0,cw-12.0,28.0],"×",21.0,FG));
        let width=(w-44.0).max(1.0);
        let mut row=|i:usize,title:&str,value:&str|{
            let yy=y+70.0+i as f32*68.0;
            content.children.push(LayerNode{panel:Some(plate(Rect([x+22.0,yy,width,60.0]),14.0,[1.0,1.0,1.0,0.36])),..Default::default()});
            content.children.push(label([x+36.0,yy+9.0,width-28.0,24.0],title,15.0,FG));
            content.children.push(label([x+36.0,yy+31.0,width-28.0,24.0],value,13.0,SECONDARY));
        };
        match self.page{
            Page::General=>{
                row(0,"Search sources","Applications, files, clipboard and calculator");
                row(1,"Configuration","Edit supported options in your TOML file");
                let r=config_rect(l.content);let [bx,by,bw,_]=r.0;
                content.children.push(LayerNode{panel:Some(plate(r,12.0,if self.hover==Some(Hit::OpenConfig){[0.20,0.36,0.65,1.0]}else{ACCENT})),..Default::default()});
                content.children.push(label([bx+14.0,by+9.0,bw-22.0,26.0],"Open configuration",14.0,[255;4]));
                if let Some(status)=&self.status{content.children.push(label([x+22.0,y+278.0,width,52.0],status,13.0,SECONDARY));}
            }
            Page::Launcher=>{
                row(0,"Width",&format!("{} logical px · fixed",self.config.launcher_width()));
                row(1,"Vertical position",&format!("{:.0}% from the top · fixed",self.config.vertical_anchor()*100.0));
                row(2,"Navigation","Tab: modes · Down: results · Esc: close");
            }
            Page::Appearance=>{
                let p=self.config.glass_params();
                row(0,"Theme","macos-style · current preset");
                row(1,"Corner radius",&format!("{:.0} px · continuous corners",p.radius));
                row(2,"Material opacity",&format!("{:.0}% · theme preset",p.base_alpha*100.0));
            }
            Page::Language=>{
                row(0,"Interface language","English · current");
                row(1,"Translations","Additional languages are not available yet");
            }
            Page::About=>{
                row(0,"hks-shell",concat!("Version ",env!("CARGO_PKG_VERSION")," · Rust / Wayland"));
                row(1,"Renderer","wgpu / Vulkan · Glyphon");
                row(2,"Project","github.com/HroftKopf/hks-shell");
            }
        }
        content.children.push(label([x+22.0,y+h-30.0,width,23.0],"Settings preview  ·  More controls are in development",12.0,SECONDARY));
        LayerNode{children:vec![sidebar,content],..Default::default()}
    }
}
fn label(rect:[f32;4],text:&str,font_size:f32,color:[u8;4])->LayerNode{
    LayerNode{label:Some(Label{text:text.into(),rect:Rect(rect),font_size,color}),..Default::default()}
}
fn plate(rect:Rect,radius:f32,fill:[f32;4])->Panel{
    Panel{rect:rect.0,radius,transition:1.0,fill,outline:[0.0;4],outline_width:0.0,opacity:1.0}
}
fn glass(rect:Rect,alpha:f32)->LayerNode{
    let mut p=plate(rect,crate::config::CORNER_RADIUS,[234.0/255.0,245.0/255.0,250.0/255.0,alpha]);
    p.outline=[103.0/255.0,121.0/255.0,132.0/255.0,0.52];
    p.outline_width=0.8;
    LayerNode{panel:Some(p),mask_to_panel:true,..Default::default()}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn sidebar_fixed_and_gap_transparent(){
        let a=panels([900,600]);let b=panels([1100,700]);
        assert_eq!(a[0].0[2],SIDEBAR);
        assert_eq!(a[0].0[2],b[0].0[2]);
        assert_eq!(b[1].0[2]-a[1].0[2],200.0);
        assert_eq!(hit([900,600],Page::General,[218.0,110.0]),None);
    }
    #[test]fn hit_targets_follow_layout(){
        let size=MINIMUM;let l=layout(size).unwrap();let [x,y,_,_]=category_rows(l.sidebar)[1].0;
        assert_eq!(hit(size,Page::General,[(x+3.0)as f64,(y+3.0)as f64]),Some(Hit::Category(Page::Launcher)));
        let [x,y,_,_]=config_rect(l.content).0;
        assert_eq!(hit(size,Page::General,[(x+2.0)as f64,(y+2.0)as f64]),Some(Hit::OpenConfig));
        assert_eq!(hit(size,Page::Appearance,[(x+2.0)as f64,(y+2.0)as f64]),None);
    }
}
