//! Logical layout only; no GPU or Wayland dependencies.
#![allow(dead_code)]
use super::hierarchy::Rect;
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct SplitLayout {pub sidebar:Rect,pub content:Rect}
pub fn horizontal_split(size:[f32;2],padding:f32,gap:f32,sidebar:f32,min_content:f32)->Option<SplitLayout> {
    if !size.into_iter().chain([padding,gap,sidebar,min_content]).all(|x|x.is_finite()&&x>=0.0) {return None;}
    let h=size[1]-2.0*padding;
    let available=size[0]-2.0*padding-gap-sidebar;
    if h<=0.0 || available<min_content || available<=0.0 {return None;}
    Some(SplitLayout{sidebar:Rect([padding,padding,sidebar,h]),
        content:Rect([padding+sidebar+gap,padding,available,h])})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn sidebar_fixed_content_resizes() {
        let a=horizontal_split([800.0,500.0],16.0,12.0,200.0,240.0).unwrap();
        let b=horizontal_split([1000.0,600.0],16.0,12.0,200.0,240.0).unwrap();
        assert_eq!(a.sidebar.0[2],b.sidebar.0[2]);
        assert_eq!(b.content.0[2]-a.content.0[2],200.0);
        assert!(horizontal_split([400.0,500.0],16.0,12.0,200.0,240.0).is_none());
    }
}
