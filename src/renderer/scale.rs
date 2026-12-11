//! Logical dimensions are authoritative; buffer rounding is raster-only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderContext {
    pub logical: (u32,u32),
    pub display_scale: f32,
    pub render_scale: f32,
    pub buffer: (u32,u32),
}
impl RenderContext {
    pub fn new(width:u32,height:u32,display_scale:f32,render_scale:f32)->Self {
        let logical=(width.max(1),height.max(1));
        let buffer=((logical.0 as f32*render_scale).round().max(1.0) as u32,
                    (logical.1 as f32*render_scale).round().max(1.0) as u32);
        Self{logical,display_scale,render_scale,buffer}
    }
    pub fn raster_scale(self)->[f32;2] {
        [self.buffer.0 as f32/self.logical.0 as f32,self.buffer.1 as f32/self.logical.1 as f32]
    }
    pub fn logical_padding(self,pad:u32)->[f32;2] {
        let [sx,sy]=self.raster_scale();
        [pad as f32/sx,pad as f32/sy]
    }
    pub fn resized(self,width:u32,height:u32)->Self {
        Self::new(width,height,self.display_scale,self.render_scale)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounding_never_changes_design() {
        for scale in [1.0,1.1,1.2,1.25,1.5,2.0] {
            for h in 54..=720 {
                let c=RenderContext::new(580,h,scale,scale);
                let [sx,sy]=c.raster_scale();
                assert_eq!(c.logical,(580,h));
                assert!((c.buffer.0 as f32/sx-580.0).abs()<0.001);
                assert!((c.buffer.1 as f32/sy-h as f32).abs()<0.001);
            }
        }
    }
}
