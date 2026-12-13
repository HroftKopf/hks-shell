//! Native notification banner scene. The D-Bus bridge owns lifecycle/IDs;
//! this process only renders snapshots and sends user actions back.
use crate::renderer::{hierarchy::{Label,LayerNode,Rect,SceneIcon,Transform},panels::Panel};
use std::{io::{BufRead,Write},process::{Child,Command,Stdio},sync::mpsc::{self,Receiver},time::{Duration,Instant}};
pub const WIDTH:u32=380;
const CARD_H:u32=112;
const GAP:u32=10;
const PAD:u32=12;
const FG:[u8;4]=[27,27,30,255];
const SECONDARY:[u8;4]=[91,91,97,255];
pub fn start_bridge()->Option<Child>{
    let data=std::env::var_os("XDG_DATA_HOME").filter(|p|!p.is_empty()).map(std::path::PathBuf::from)
        .or_else(||std::env::var_os("HOME").map(std::path::PathBuf::from).map(|p|p.join(".local/share")))?;
    let installed=data.join("hks-shell/notification-bridge.py");
    let script=if installed.is_file(){installed}else{std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/notification-bridge.py")};
    let exe=std::env::current_exe().ok()?;
    match Command::new("python3").arg(script).arg(exe).stdin(Stdio::piped()).stdout(Stdio::null()).spawn(){
        Ok(child)=>Some(child),Err(e)=>{eprintln!("hks-shell notification bridge: {e}");None}
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Card{id:u32,app:String,icon:String,title:String,body:String,default:bool,actions:Vec<String>}
#[derive(Debug)]
struct Snapshot{sound:bool,cards:Vec<Card>}
fn play_sound(){let cfg=crate::config::Config::load();if cfg.notifications.enabled&&cfg.notifications.sounds{crate::audio::play(&cfg.sound);}}
fn unhex(s:&str)->Option<String>{
    if s.len()%2!=0||s.len()>10000{return None;}
    let bytes=s.as_bytes().chunks_exact(2).map(|b|std::str::from_utf8(b).ok().and_then(|b|u8::from_str_radix(b,16).ok())).collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}
fn parse(line:&str)->Option<Snapshot>{
    let mut parts=line.trim_end_matches(['\r','\n']).split('|');
    let sound=match parts.next()?{"0"=>false,"1"=>true,_=>return None};
    let mut cards=Vec::new();
    for row in parts.filter(|s|!s.is_empty()).take(3){
        let f=row.split('\t').collect::<Vec<_>>();if f.len()<6||f.len()>9{return None;}
        cards.push(Card{id:f[0].parse().ok()?,app:unhex(f[1])?,icon:unhex(f[2])?,title:unhex(f[3])?,body:unhex(f[4])?,default:f[5]=="1",actions:f[6..].iter().map(|s|unhex(s)).collect::<Option<_>>()?});
    }
    Some(Snapshot{sound,cards})
}
pub struct View{
    rx:Receiver<Snapshot>,cards:Vec<Card>,started:Instant,closing:Option<Instant>,disconnected:bool,
    pub hover:Option<(u32,i32)>,
}
impl View{
    pub fn new()->Option<Self>{
        let (tx,rx)=mpsc::channel();
        std::thread::spawn(move||{
            for line in std::io::stdin().lock().lines(){
                let Ok(line)=line else{break;};
                if let Some(s)=parse(&line){if tx.send(s).is_err(){break;}}
            }
        });
        let first=rx.recv().ok()?;
        if first.cards.is_empty(){return None;}
        if first.sound{play_sound();}
        Some(Self{rx,cards:first.cards,started:Instant::now(),closing:None,disconnected:false,hover:None})
    }
    pub fn size(&self)->[u32;2]{[WIDTH,PAD*2+self.cards.len().max(1) as u32*CARD_H+(self.cards.len().saturating_sub(1) as u32)*GAP]}
    pub fn poll(&mut self)->bool{
        let mut dirty=false;
        loop{match self.rx.try_recv(){
            Ok(s)=>{
                if s.sound&&!s.cards.is_empty(){play_sound();}
                if s.cards.is_empty(){if self.closing.is_none(){self.closing=Some(Instant::now());dirty=true;}}
                else if self.cards!=s.cards||self.closing.is_some(){
                    self.cards=s.cards;self.closing=None;self.hover=None;dirty=true;
                }
            }
            Err(mpsc::TryRecvError::Empty)=>break,
            Err(mpsc::TryRecvError::Disconnected)=>{self.disconnected=true;break;}
        }}
        dirty
    }
    pub fn finished(&self)->bool{self.disconnected||self.closing.is_some_and(|t|t.elapsed()>=Duration::from_millis(120))}
    pub fn opacity(&self)->(f32,bool){
        if let Some(t)=self.closing{let p=(t.elapsed().as_secs_f32()/0.12).clamp(0.0,1.0);return (1.0-p,p>=1.0);}
        let p=(self.started.elapsed().as_secs_f32()/0.18).clamp(0.0,1.0);
        (1.0-(1.0-p).powi(3),p>=1.0)
    }
    pub fn regions(&self)->Vec<[i32;4]>{(0..self.cards.len()).map(|i|{let r=card_rect(i).0;r.map(|n|n as i32)}).collect()}
    fn hit(&self,p:[f64;2])->Option<(u32,i32)>{
        if self.closing.is_some(){return None;}
        for (i,c) in self.cards.iter().enumerate(){
            let r=card_rect(i);if !inside(r,p){continue;}
            if inside(close_rect(r),p){return Some((c.id,-2));}
            for (j,a) in action_rects(r,c.actions.len()).into_iter().enumerate(){if inside(a,p){return Some((c.id,j as i32));}}
            if c.default{return Some((c.id,-1));}
        }
        None
    }
    pub fn pointer(&mut self,p:Option<[f64;2]>)->bool{let next=p.and_then(|p|self.hit(p));let changed=next!=self.hover;self.hover=next;changed}
    pub fn click(&self,p:[f64;2]){
        if let Some((id,action))=self.hit(p){
            let mut out=std::io::stdout().lock();
            if action==-2{let _=writeln!(out,"close\t{id}");}else{let _=writeln!(out,"action\t{id}\t{action}");}let _=out.flush();
        }
    }
    pub fn scene(&self)->LayerNode{
        let mut root=LayerNode::default();
        for (i,c) in self.cards.iter().enumerate(){
            let r=card_rect(i);let [x,y,w,h]=r.0;
            let mut shadow=panel(Rect([x,y+3.0,w,h]),17.0,[0.0,0.0,0.0,0.19]);shadow.shadow_softness=9.0;
            root.children.push(LayerNode{panel:Some(shadow),..Default::default()});
            let mut bg=panel(r,17.0,[0.96,0.96,0.97,0.91]);bg.outline=[1.0,1.0,1.0,0.72];bg.outline_width=0.8;
            let mut card=LayerNode{panel:Some(bg),mask_to_panel:true,..Default::default()};
            let icon=if c.icon.starts_with('/') {c.icon.clone()}else{format!("mixer-app:{}\n{}",c.icon,c.app)};
            card.children.push(LayerNode{icon:Some(SceneIcon{name:icon,rect:Rect([x+12.0,y+12.0,26.0,26.0]),opacity:1.0}),..Default::default()});
            card.children.push(text(Rect([x+46.0,y+9.0,w-104.0,18.0]),&c.app,11.0,SECONDARY,1));
            card.children.push(text(Rect([x+46.0,y+27.0,w-63.0,22.0]),&c.title,14.0,FG,1));
            let bh=if c.actions.is_empty(){h-55.0}else{h-78.0};
            card.children.push(text(Rect([x+46.0,y+50.0,w-62.0,bh.max(18.0)]),&c.body,12.0,FG,0));
            let close=close_rect(r);
            if self.hover==Some((c.id,-2)){card.children.push(LayerNode{panel:Some(panel(close,10.0,[0.0,0.0,0.0,0.08])),..Default::default()});}
            card.children.push(text(close,"×",15.0,SECONDARY,2));
            for (j,(ar,name)) in action_rects(r,c.actions.len()).into_iter().zip(&c.actions).enumerate(){
                let hover=self.hover==Some((c.id,j as i32));
                card.children.push(LayerNode{panel:Some(panel(ar,5.0,if hover{[0.78,0.79,0.82,1.0]}else{[0.86,0.86,0.88,0.9]})),..Default::default()});
                card.children.push(text(ar,name,11.0,FG,2));
            }
            root.children.push(card);
        }
        root
    }
}
fn card_rect(i:usize)->Rect{Rect([PAD as f32,(PAD+i as u32*(CARD_H+GAP)) as f32,(WIDTH-2*PAD) as f32,CARD_H as f32])}
fn close_rect(r:Rect)->Rect{let [x,y,w,_]=r.0;Rect([x+w-34.0,y+8.0,24.0,24.0])}
fn action_rects(r:Rect,n:usize)->Vec<Rect>{
    if n==0{return Vec::new();}
    let [x,y,w,h]=r.0;let aw=(w-24.0-(n-1) as f32*6.0)/n as f32;
    (0..n).map(|i|Rect([x+12.0+i as f32*(aw+6.0),y+h-29.0,aw,21.0])).collect()
}
fn inside(r:Rect,p:[f64;2])->bool{let [x,y,w,h]=r.0.map(f64::from);p[0]>=x&&p[0]<x+w&&p[1]>=y&&p[1]<y+h}
fn panel(r:Rect,radius:f32,fill:[f32;4])->Panel{Panel{rect:r.0,radius,transition:1.0,fill,outline:[0.0;4],outline_width:0.0,opacity:1.0,shadow_softness:0.0}}
fn text(r:Rect,s:&str,size:f32,color:[u8;4],align:u8)->LayerNode{LayerNode{label:Some(Label{text:s.into(),rect:r,font_size:size,color,input_caret:None,row_align:align,align_right:false}),..Default::default()}}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn snapshot_roundtrip(){let s=parse("1|7\t446973636f7264\t\t4869\t68656c6c6f\t1\t4f70656e\n").unwrap();assert!(s.sound);assert_eq!(s.cards[0].app,"Discord");assert_eq!(s.cards[0].actions,vec!["Open"]);assert!(parse("0|1\tZZ\t\t\t\t0").is_none());}
    #[test]fn stack_regions_do_not_overlap(){let a=card_rect(0).0;let b=card_rect(1).0;assert!(a[1]+a[3]<b[1]);assert_eq!(action_rects(card_rect(0),3).len(),3);}
}
