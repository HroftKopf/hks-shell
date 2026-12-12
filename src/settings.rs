//! Settings layout and interaction, in logical coordinates.
//! Shared by the xdg-shell host and layout tests; no Wayland or GPU ownership.
use crate::renderer::{hierarchy::{Label,LayerNode,Rect,SceneIcon},layout::{horizontal_split,vertical_rows},panels::Panel};

pub const CORNER_RADIUS:f32=24.0;
const MAX_GROUP_WIDTH:f32=680.0;
const SIDEBAR:f32=200.0;
const PADDING:f32=12.0;
const GAP:f32=12.0;
const FG:[u8;4]=[34,48,57,255];
const SECONDARY:[u8;4]=[75,94,105,255];
const MUTED:[u8;4]=[125,139,145,255];
const ACCENT:[f32;4]=[57.0/255.0,111.0/255.0,200.0/255.0,1.0];
const ACCENT_TEXT:[u8;4]=[40,97,187,255];
const GROUP_FILL:[f32;4]=[1.0,1.0,1.0,0.38];
const ROW_H:f32=36.0;
const HISTORY_MAX:usize=64;
pub const INITIAL:[u32;2]=[820,560];
pub const MINIMUM:[u32;2]=[680,420];

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Page {General,Launcher,Appearance,Language,About}
const PAGES:[Page;5]=[Page::General,Page::Launcher,Page::Appearance,Page::Language,Page::About];
impl Page {
    fn title(self)->&'static str {match self{Self::General=>"General",Self::Launcher=>"Launcher",Self::Appearance=>"Appearance",Self::Language=>"Language",Self::About=>"About"}}
    fn icon(self)->&'static str {match self{Self::General=>"filetype:settings-general",Self::Launcher=>"filetype:settings-launcher",Self::Appearance=>"filetype:settings-appearance",Self::Language=>"filetype:settings-language",Self::About=>"filetype:settings-about"}}
    fn next(self,back:bool)->Self{let i=PAGES.iter().position(|p|*p==self).unwrap_or(0);PAGES[(i+if back{PAGES.len()-1}else{1})%PAGES.len()]}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Hit {Category(Page),Back,Forward,OpenConfig,PositionDown,PositionUp,ReduceTransparency}
pub struct Settings {
    page:Page,
    history:Vec<Page>,
    history_index:usize,
    hover:Option<Hit>,
    status:Option<String>,
    config:crate::config::Config,
}
impl Default for Settings {
    fn default()->Self {Self{page:Page::General,history:vec![Page::General],history_index:0,hover:None,status:None,config:crate::config::Config::load()}}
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
    vertical_rows(Rect([x,y+64.0,w,h-64.0]),10.0,32.0,3.0,PAGES.len())
}
fn nav_rect(content:Rect,forward:bool)->Rect{
    let [x,y,_,_]=group_rect(content,59.0,1).0;
    Rect([x+if forward{30.0}else{0.0},y-70.0,30.0,32.0])
}
fn group_rect(content:Rect,top:f32,count:usize)->Rect{
    let [x,y,w,_]=content.0;
    let width=(w-32.0).min(MAX_GROUP_WIDTH);
    Rect([x+(w-width)*0.5,y+top+23.0,width,ROW_H*count as f32])
}
fn config_rect(content:Rect)->Rect{
    group_rect(content,167.0,1)
}
fn position_rect(content:Rect,up:bool)->Rect{
    let [x,y,w,_]=group_rect(content,59.0,2).0;
    Rect([x+w-12.0-if up{26.0}else{58.0},y+ROW_H+5.0,26.0,26.0])
}
fn transparency_row(content:Rect)->Rect{
    let [x,y,w,_]=group_rect(content,59.0,4).0;
    Rect([x,y+3.0*ROW_H,w,ROW_H])
}
fn toggle_rect(row:Rect)->Rect{
    let [x,y,w,h]=row.0;Rect([x+w-12.0-38.0,y+(h-22.0)*0.5,38.0,22.0])
}
fn hit(size:[u32;2],page:Page,p:[f64;2])->Option<Hit>{
    let l=layout(size)?;
    if contains(nav_rect(l.content,false),p){return Some(Hit::Back);}
    if contains(nav_rect(l.content,true),p){return Some(Hit::Forward);}
    if page==Page::General && contains(config_rect(l.content),p){return Some(Hit::OpenConfig);}
    if page==Page::Appearance && contains(toggle_rect(transparency_row(l.content)),p){return Some(Hit::ReduceTransparency);}
    if page==Page::Launcher{
        if contains(position_rect(l.content,false),p){return Some(Hit::PositionDown);}
        if contains(position_rect(l.content,true),p){return Some(Hit::PositionUp);}
    }
    category_rows(l.sidebar).into_iter().zip(PAGES).find_map(|(r,page)|contains(r,p).then_some(Hit::Category(page)))
}
impl Settings {
    fn can_back(&self)->bool{self.history_index>0}
    fn can_forward(&self)->bool{self.history_index+1<self.history.len()}
    fn active_hit(&self,size:[u32;2],p:[f64;2])->Option<Hit>{
        hit(size,self.page,p).filter(|h|match h{Hit::Back=>self.can_back(),Hit::Forward=>self.can_forward(),Hit::PositionDown=>self.config.position_percent()>20,Hit::PositionUp=>self.config.position_percent()<60,_=>true})
    }
    fn show_page(&mut self,page:Page){
        self.page=page;
        self.hover=None;
        self.status=None;
        self.config=crate::config::Config::load();
    }
    fn select(&mut self,page:Page){
        if page==self.page{return;}
        self.history.truncate(self.history_index+1);
        self.history.push(page);
        if self.history.len()>HISTORY_MAX{self.history.remove(0);}
        self.history_index=self.history.len()-1;
        self.show_page(page);
    }
    fn travel(&mut self,forward:bool){
        if forward && self.can_forward(){self.history_index+=1;}
        else if !forward && self.can_back(){self.history_index-=1;}
        else{return;}
        let page=self.history[self.history_index];self.show_page(page);
    }
    pub fn pointer(&mut self,size:[u32;2],p:Option<[f64;2]>)->bool{
        let next=p.and_then(|p|self.active_hit(size,p));let changed=next!=self.hover;self.hover=next;changed
    }
    pub fn clickable(&self)->bool {self.hover.is_some()}
    pub fn navigate(&mut self,back:bool){self.select(self.page.next(back));}
    pub fn activate(&mut self,size:[u32;2],p:[f64;2]){
        match self.active_hit(size,p){
            Some(Hit::Category(page))=>self.select(page),
            Some(Hit::Back)=>self.travel(false),
            Some(Hit::Forward)=>self.travel(true),
            Some(Hit::OpenConfig)=>self.open_config(),
            Some(Hit::PositionDown)=>self.change_position(false),
            Some(Hit::PositionUp)=>self.change_position(true),
            Some(Hit::ReduceTransparency)=>self.toggle_transparency(),
            None=>{}
        }
        self.pointer(size,Some(p));
    }
    fn change_position(&mut self,up:bool){
        // Reload first, so repeated edits use the latest on-disk value.
        let current=crate::config::Config::load().position_percent();
        let next=if up{current.saturating_add(5).min(60)}else{current.saturating_sub(5).max(20)};
        match crate::config::save_position(next){
            Ok(())=>{self.config=crate::config::Config::load();self.status=Some("Saved. Applies the next time the launcher opens.".into());}
            Err(err)=>self.status=Some(format!("Could not save: {err}")),
        }
    }
    fn toggle_transparency(&mut self){
        match crate::config::toggle_reduce_transparency(){
            Ok(())=>{self.config=crate::config::Config::load();self.status=Some("Saved. Applies to the launcher and settings.".into());}
            Err(err)=>self.status=Some(format!("Could not save: {err}")),
        }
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
        let translucent=blur && !self.config.glass.reduce_transparency;
        let mut sidebar=glass(l.sidebar,if translucent{0.80}else{1.0});
        let [sx,sy,sw,_]=l.sidebar.0;
        sidebar.children.push(label([sx+19.0,sy+14.0,sw-38.0,25.0],"Settings",18.0,FG));
        sidebar.children.push(label([sx+19.0,sy+49.0,sw-38.0,18.0],"Categories",11.0,SECONDARY));
        for (r,page) in category_rows(l.sidebar).into_iter().zip(PAGES){
            let selected=page==self.page;
            let [x,y,w,h]=r.0;
            let mut item=LayerNode::default();
            if selected || self.hover==Some(Hit::Category(page)){
                item.panel=Some(plate(r,8.0,if selected{ACCENT}else{[0.28,0.34,0.39,0.10]}));
            }
            item.children.push(LayerNode{icon:Some(SceneIcon{name:page.icon().into(),rect:Rect([x+8.0,y+5.0,22.0,22.0]),opacity:1.0}),..Default::default()});
            item.children.push(label([x+38.0,y+7.0,w-44.0,h-4.0],page.title(),14.0,if selected{[255;4]}else{FG}));
            sidebar.children.push(item);
        }

        let mut content=glass(l.content,if translucent{0.91}else{1.0});
        let [_,y,_,_]=l.content.0;
        let [group_x,_,group_w,_]=group_rect(l.content,59.0,1).0;
        let back=nav_rect(l.content,false);let forward=nav_rect(l.content,true);
        content.children.push(LayerNode{panel:Some(plate(Rect([back.0[0],back.0[1],60.0,32.0]),16.0,[1.0,1.0,1.0,0.54])),..Default::default()});
        for (r,target,enabled,symbol) in [(back,Hit::Back,self.can_back(),"‹"),(forward,Hit::Forward,self.can_forward(),"›")]{
            let [bx,by,bw,bh]=r.0;
            if enabled && self.hover==Some(target){content.children.push(LayerNode{panel:Some(plate(r,15.0,[0.28,0.34,0.39,0.11])),..Default::default()});}
            content.children.push(label([bx+10.0,by+1.0,bw-10.0,bh],symbol,23.0,if enabled{FG}else{MUTED}));
        }
        content.children.push(label([group_x+72.0,y+14.0,group_w-72.0,31.0],self.page.title(),20.0,FG));

        match self.page{
            Page::General=>{
                add_group(&mut content,l.content,59.0,"Search",&[
                    ("Search sources","Apps, Files, Clipboard"),
                    ("Calculator","Built-in"),
                ],false,false);
                add_group(&mut content,l.content,167.0,"Configuration",&[
                    ("Configuration file","Open ›"),
                ],true,self.hover==Some(Hit::OpenConfig));
                if let Some(status)=&self.status{content.children.push(label([group_x+4.0,y+234.0,group_w-8.0,55.0],status,12.0,SECONDARY));}
            }
            Page::Launcher=>{
                let width=format!("{} px · fixed",self.config.launcher_width());
                add_group(&mut content,l.content,59.0,"Window",&[("Width",&width),("Vertical position","")],false,false);
                let minus=position_rect(l.content,false);
                let plus=position_rect(l.content,true);
                let [gx,gy,gw,_]=group_rect(l.content,59.0,2).0;
                let position=format!("{}%",self.config.position_percent());
                let value_left=gx+gw*0.52;
                content.children.push(right_label([value_left,gy+ROW_H+9.0,(minus.0[0]-value_left-9.0).max(1.0),24.0],&position,13.0,SECONDARY));
                for (rect,target,enabled,symbol) in [(minus,Hit::PositionDown,self.config.position_percent()>20,"−"),(plus,Hit::PositionUp,self.config.position_percent()<60,"+") ]{
                    let [bx,by,bw,bh]=rect.0;
                    let fill=if enabled && self.hover==Some(target){[0.28,0.34,0.39,0.20]}else{[0.28,0.34,0.39,0.08]};
                    content.children.push(LayerNode{panel:Some(plate(rect,7.0,fill)),..Default::default()});
                    content.children.push(label([bx+8.0,by+2.0,bw-8.0,bh],symbol,15.0,if enabled{FG}else{MUTED}));
                }
                add_group(&mut content,l.content,167.0,"Navigation",&[("Mode selector","Tab"),("Browse results","Down"),("Close launcher","Esc")],false,false);
                if let Some(status)=&self.status{content.children.push(label([gx+4.0,y+310.0,gw-8.0,44.0],status,12.0,SECONDARY));}
            }
            Page::Appearance=>{
                let p=self.config.glass_params();
                let radius=format!("{:.0} px",p.radius);
                let reduced=self.config.glass.reduce_transparency;
                let opacity=format!("{:.0}%",p.base_alpha*100.0);
                add_group(&mut content,l.content,59.0,"Theme",&[("Appearance","macOS-style"),("Material",if reduced{"Opaque"}else{"Glass"}),("Opacity",&opacity),("Reduce transparency","")],false,false);
                add_toggle(&mut content,toggle_rect(transparency_row(l.content)),reduced,self.hover==Some(Hit::ReduceTransparency));
                add_group(&mut content,l.content,239.0,"Windows",&[("Launcher corner radius",&radius),("Corners","Continuous")],false,false);
                if let Some(status)=&self.status{content.children.push(label([group_x+4.0,y+346.0,group_w-8.0,36.0],status,12.0,SECONDARY));}
            }
            Page::Language=>{
                add_group(&mut content,l.content,59.0,"Language",&[("Interface language","English")],false,false);
                content.children.push(label([group_x+4.0,y+135.0,group_w-8.0,44.0],"Additional translations are not available yet.",12.0,SECONDARY));
            }
            Page::About=>{
                add_group(&mut content,l.content,59.0,"hks-shell",&[("Version",env!("CARGO_PKG_VERSION")),("Platform","Linux / Wayland"),("Renderer","wgpu / Glyphon")],false,false);
                content.children.push(label([group_x+4.0,y+208.0,group_w-8.0,40.0],"github.com/HroftKopf/hks-shell",13.0,SECONDARY));
            }
        }
        LayerNode{children:vec![sidebar,content],..Default::default()}
    }
}
/// One rounded group, not one card per setting. The value column stays
/// independent of label width and the separators share the group's inset.
fn add_group(root:&mut LayerNode,content:Rect,top:f32,title:&str,rows:&[(&str,&str)],action:bool,hover:bool){
    let [_,y,_,_]=content.0;
    let rect=group_rect(content,top,rows.len());
    let [gx,gy,gw,gh]=rect.0;
    root.children.push(label([gx+4.0,y+top,gw-8.0,22.0],title,13.0,FG));
    let mut group=LayerNode{panel:Some(plate(rect,11.0,if hover{[1.0,1.0,1.0,0.70]}else{GROUP_FILL})),..Default::default()};
    let value_x=gx+gw*0.52;
    for (i,(name,value)) in rows.iter().enumerate(){
        let yy=gy+i as f32*ROW_H;
        if i>0{
            group.children.push(LayerNode{panel:Some(plate(Rect([gx+12.0,yy,gw-24.0,1.0]),0.5,[0.28,0.34,0.39,0.14])),..Default::default()});
        }
        group.children.push(label([gx+12.0,yy+9.0,(value_x-gx-22.0).max(1.0),24.0],name,13.0,FG));
        if !value.is_empty(){group.children.push(right_label([value_x,yy+9.0,(gx+gw-12.0-value_x).max(1.0),24.0],value,13.0,if action{ACCENT_TEXT}else{SECONDARY}));}
    }
    group.clip=Some(Rect([gx,gy,gw,gh]));
    root.children.push(group);
}
fn add_toggle(root:&mut LayerNode,rect:Rect,on:bool,hover:bool){
    let [x,y,w,h]=rect.0;
    let fill=match (on,hover){
        (true,true)=>[0.18,0.36,0.66,1.0],
        (true,false)=>ACCENT,
        (false,true)=>[0.43,0.48,0.52,0.52],
        (false,false)=>[0.43,0.48,0.52,0.34],
    };
    root.children.push(LayerNode{panel:Some(plate(rect,h*0.5,fill)),..Default::default()});
    let diameter=h-4.0;
    let left=x+if on{w-diameter-2.0}else{2.0};
    root.children.push(LayerNode{panel:Some(plate(Rect([left,y+2.0,diameter,diameter]),diameter*0.5,[1.0;4])),..Default::default()});
}
fn label(rect:[f32;4],text:&str,font_size:f32,color:[u8;4])->LayerNode{
    LayerNode{label:Some(Label{text:text.into(),rect:Rect(rect),font_size,color,align_right:false}),..Default::default()}
}
fn right_label(rect:[f32;4],text:&str,font_size:f32,color:[u8;4])->LayerNode{
    LayerNode{label:Some(Label{text:text.into(),rect:Rect(rect),font_size,color,align_right:true}),..Default::default()}
}
fn plate(rect:Rect,radius:f32,fill:[f32;4])->Panel{
    Panel{rect:rect.0,radius,transition:1.0,fill,outline:[0.0;4],outline_width:0.0,opacity:1.0}
}
fn glass(rect:Rect,alpha:f32)->LayerNode{
    let mut p=plate(rect,CORNER_RADIUS,[234.0/255.0,245.0/255.0,250.0/255.0,alpha]);
    p.outline=[103.0/255.0,121.0/255.0,132.0/255.0,0.52];
    p.outline_width=0.8;
    LayerNode{panel:Some(p),mask_to_panel:true,..Default::default()}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn sidebar_fixed_and_gap_transparent(){
        let a=panels(INITIAL);let b=panels([1020,700]);
        assert_eq!(a[0].0[2],SIDEBAR);
        assert_eq!(a[0].0[2],b[0].0[2]);
        assert_eq!(b[1].0[2]-a[1].0[2],200.0);
        assert_eq!(hit(INITIAL,Page::General,[218.0,110.0]),None);
    }
    #[test]fn hit_targets_follow_layout(){
        let size=MINIMUM;let l=layout(size).unwrap();let [x,y,_,_]=category_rows(l.sidebar)[1].0;
        assert_eq!(hit(size,Page::General,[(x+3.0)as f64,(y+3.0)as f64]),Some(Hit::Category(Page::Launcher)));
        let [x,y,_,_]=config_rect(l.content).0;
        assert_eq!(hit(size,Page::General,[(x+2.0)as f64,(y+2.0)as f64]),Some(Hit::OpenConfig));
        assert_eq!(hit(size,Page::Appearance,[(x+2.0)as f64,(y+2.0)as f64]),None);
    }
    #[test]fn groups_have_bounded_width_and_buttons_match(){
        let l=layout([1800,800]).unwrap();
        assert_eq!(group_rect(l.content,59.0,2).0[2],MAX_GROUP_WIDTH);
        for (up,expected) in [(false,Hit::PositionDown),(true,Hit::PositionUp)]{
            let [x,y,_,_]=position_rect(l.content,up).0;
            assert_eq!(hit([1800,800],Page::Launcher,[(x+5.0)as f64,(y+5.0)as f64]),Some(expected));
        }
        assert_eq!(CORNER_RADIUS,24.0);
    }
    #[test]fn transparency_toggle_hit_and_removed_close(){
        let size=MINIMUM;let l=layout(size).unwrap();
        let [x,y,_,_]=toggle_rect(transparency_row(l.content)).0;
        assert_eq!(hit(size,Page::Appearance,[(x+4.0)as f64,(y+4.0)as f64]),Some(Hit::ReduceTransparency));
        assert_eq!(hit(size,Page::General,[(l.sidebar.0[0]+24.0)as f64,(l.sidebar.0[1]+24.0)as f64]),None);
    }
    #[test]fn navigation_history_branches_after_back(){
        let mut s=Settings{page:Page::General,history:vec![Page::General],history_index:0,hover:None,status:None,config:crate::config::Config::default()};
        assert!(!s.can_back()&&!s.can_forward());
        s.select(Page::Appearance);s.select(Page::Language);
        s.travel(false);assert_eq!(s.page,Page::Appearance);assert!(s.can_forward());
        s.travel(true);assert_eq!(s.page,Page::Language);
        s.travel(false);s.select(Page::About);assert!(!s.can_forward());
        s.travel(false);assert_eq!(s.page,Page::Appearance);
    }
}
