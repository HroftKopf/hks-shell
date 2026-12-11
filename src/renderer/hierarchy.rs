//! Ordered tree of positioned panel descriptions. Positive uniform scaling
//! preserves the circular middle arc; clipping is rectangular, not a mask.
#![allow(dead_code)]
use super::panels::Panel;

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Rect(pub [f32;4]);
impl Rect {
    pub fn intersect(self,other:Self)->Option<Self> {
        let [x,y,w,h]=self.0;
        let [a,b,c,d]=other.0;
        let left=x.max(a); let top=y.max(b);
        let right=(x+w).min(a+c); let bottom=(y+h).min(b+d);
        (right>left && bottom>top).then_some(Self([left,top,right-left,bottom-top]))
    }
}
#[derive(Clone,Copy,Debug)]
pub struct Transform {pub origin:[f32;2],pub scale:f32,pub opacity:f32}
impl Default for Transform {
    fn default()->Self {Self{origin:[0.0;2],scale:1.0,opacity:1.0}}
}
impl Transform {
    fn compose(self,child:Self)->Self {
        Self{origin:[self.origin[0]+child.origin[0]*self.scale,self.origin[1]+child.origin[1]*self.scale],
            scale:self.scale*child.scale,opacity:self.opacity*child.opacity}
    }
    fn rect(self,r:Rect)->Rect {
        let [x,y,w,h]=r.0;
        Rect([self.origin[0]+x*self.scale,self.origin[1]+y*self.scale,w*self.scale,h*self.scale])
    }
}
#[derive(Debug,Default)]
pub struct LayerNode {
    pub transform:Transform,
    pub clip:Option<Rect>,
    pub panel:Option<Panel>,
    pub children:Vec<LayerNode>,
}
impl LayerNode {
    pub fn visit(&self,target:Rect,emit:&mut impl FnMut(Panel,Rect)) {
        self.walk(Transform::default(),target,emit);
    }
    fn walk(&self,parent:Transform,clip:Rect,emit:&mut impl FnMut(Panel,Rect)) {
        let t=parent.compose(self.transform);
        if !t.scale.is_finite() || t.scale<=0.0 || !t.opacity.is_finite() || t.opacity<=0.0
            || !t.origin.iter().all(|v|v.is_finite()) {return;}
        let clip=match self.clip {
            Some(local)=>match clip.intersect(t.rect(local)) {Some(r)=>r,None=>return},
            None=>clip,
        };
        if let Some(mut panel)=self.panel {
            panel.rect=t.rect(Rect(panel.rect)).0;
            panel.radius*=t.scale;
            panel.outline_width*=t.scale;
            panel.opacity*=t.opacity.clamp(0.0,1.0);
            emit(panel,clip);
        }
        for child in &self.children {child.walk(t,clip,emit);}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn panel()->Panel {Panel{rect:[0.0,0.0,20.0,30.0],radius:5.0,transition:1.0,
        fill:[1.0;4],outline:[1.0;4],outline_width:1.0,opacity:1.0}}
    #[test]
    fn child_inherits_transform_opacity_clip_and_order() {
        let root=LayerNode{transform:Transform{origin:[10.0,20.0],scale:2.0,opacity:0.5},
            clip:Some(Rect([0.0,0.0,40.0,40.0])),panel:Some(panel()),
            children:vec![LayerNode{transform:Transform{origin:[5.0,6.0],scale:1.0,opacity:0.5},
                panel:Some(panel()),..Default::default()}]};
        let mut out=Vec::new();
        root.visit(Rect([0.0,0.0,100.0,100.0]),&mut |p,c|out.push((p,c)));
        assert_eq!(out.len(),2);
        assert_eq!(out[0].0.rect,[10.0,20.0,40.0,60.0]);
        assert_eq!(out[1].0.rect,[20.0,32.0,40.0,60.0]);
        assert_eq!(out[1].0.opacity,0.25);
        assert_eq!(out[1].1,Rect([10.0,20.0,80.0,80.0]));
    }
}
