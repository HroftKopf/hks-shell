//! Shared liquid mode-selector geometry in logical pixels.
//! Keep the constants and distance law in glass.wgsl in sync.
use crate::geometry::Curve;
pub const HEIGHT: f32 = 54.0;
pub const DURATION: f32 = 0.215;
pub const BLUR_LEVELS:u8=6;

fn smooth(a:f32,b:f32,x:f32)->f32 {
    let t=((x-a)/(b-a)).clamp(0.0,1.0); t*t*(3.0-2.0*t)
}
pub fn unit(w:f32)->f32 {(w/580.0).clamp(0.0,1.0)}
fn stride(w:f32,p:f32)->f32 {(42.0+20.0*smooth(0.0,0.68,p))*unit(w)}
pub fn main_width(w:f32,p:f32)->f32 {w-3.0*stride(w,p)}
/// Advance independently of the search panel: overshoot by 6 logical px,
/// then return smoothly. The last circle uses the existing shadow margin.
pub fn bounce(p:f32)->f32 {
    -16.0*(1.0-smooth(0.0,0.60,p))
        +6.0*smooth(0.60,0.78,p)*(1.0-smooth(0.78,1.0,p))
}
pub fn center(w:f32,p:f32,i:usize)->f32 {
    w-27.0*unit(w)-(2-i) as f32*stride(w,p)+bounce(p)*unit(w)
}
pub fn icon_alpha(p:f32)->f32 {smooth(0.20,0.60,p)}
/// Quantized Gaussian sigma (maximum 3 logical px); stable raster cache keys.
pub fn icon_blur_level(p:f32)->u8 {
    ((1.0-smooth(0.34,0.88,p))*BLUR_LEVELS as f32).round() as u8
}
pub fn input_right(w:f32,p:f32)->f32 {w-10.0-(w-main_width(w,p))*smooth(0.0,0.44,p)}
pub fn hit(w:f32,p:f32,x:f32,y:f32)->Option<usize> {
    if p<0.82 {return None;}
    (0..3).find(|&i| (x-center(w,p,i)).hypot(y-HEIGHT*0.5)<=26.5*unit(w))
}
fn union(a:f32,b:f32,k:f32)->f32 {
    if k<=0.0001 {return a.min(b);}
    let h=(k-(a-b).abs()).max(0.0)/k;
    a.min(b)-h*h*k*0.25
}
// Same support-plane distance as the continuous-panel shader.
fn panel_distance(curve:&Curve,w:f32,h:f32,x:f32,y:f32)->f32 {
    let (hw,hh,r)=curve.panel(w,h,0.0);
    let px=(x-w*0.5).abs();let py=(y-h*0.5).abs();
    let qx=px-hw+curve.span*r;let qy=py-hh+r;
    let mut d=(px-hw).max(py-hh);
    if qx>0.0&&qy>0.0 {
        for &[nx,ny,b,_] in &curve.planes {d=d.max(nx*qx+ny*qy-b*r);}
    }
    d
}
pub fn distance(curve:&Curve,w:f32,x:f32,y:f32,p:f32)->f32 {
    let old=panel_distance(curve,w,HEIGHT,x,y);
    if p<=0.0 {return old;}
    let mut d=panel_distance(curve,main_width(w,p),HEIGHT,x,y);
    let k=20.0*unit(w)*(1.0-smooth(0.72,0.98,p));
    for i in 0..3 {d=union(d,(x-center(w,p,i)).hypot(y-HEIGHT*0.5)-26.5*unit(w),k);}
    let mix=smooth(0.0,0.42,p);
    old+(d-old)*mix
}
/// Conservative surface-local pixel mask; run-length rows permit multiple
/// disjoint intervals as the necks break. No transparent gap is clickable.
pub fn region(curve:&Curve,w:f32,p:f32,dest:(i32,i32),scale:(f32,f32),center_xy:[f32;2])->Vec<[i32;4]> {
    let (dw,dh)=dest;let (sx,sy)=scale;let [cx,cy]=center_xy;
    if dw<=0||dh<=0||w<=0.0||sx<=0.0||sy<=0.0 {return Vec::new();}
    let pad=8.0;
    let left=(cx-(w*0.5+pad)*sx).floor().max(0.0) as i32;
    let right=(cx+(w*0.5+pad)*sx).ceil().min(dw as f32) as i32;
    let top=(cy-(HEIGHT*0.5+pad)*sy).floor().max(0.0) as i32;
    let bottom=(cy+(HEIGHT*0.5+pad)*sy).ceil().min(dh as f32) as i32;
    // The distance is 1-Lipschitz (plane maximum, circles, smooth union,
    // convex blend); this inset conservatively includes only covered pixels.
    let inset=0.5*(1.0/sx+1.0/sy);
    let mut out:Vec<[i32;4]>=Vec::new();
    for row in top..bottom {
        let y=(row as f32+0.5-cy)/sy+HEIGHT*0.5;
        let mut start=None;
        let mut col=left;
        while col<right {
            let x=(col as f32+0.5-cx)/sx+w*0.5;
            let d=distance(curve,w,x,y,p)+inset;
            if d<=0.0 {
                if start.is_none(){start=Some(col);}
            } else if let Some(a)=start.take(){out.push([a,row,col-a,1]);}
            // A 1-Lipschitz distance cannot cross the threshold within
            // this run; skip interior pixels without changing the mask.
            let step=((d.abs()*sx*0.95).floor() as i32).max(1);
            col=col.saturating_add(step).min(right);
        }
        if let Some(a)=start {out.push([a,row,right-a,1]);}
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn endpoints_and_gaps() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        let w=580.0;
        assert_eq!(main_width(w,1.0),394.0);
        for i in 0..3 {
            let x=center(w,1.0,i);
            assert!(distance(&c,w,x,27.0,1.0)<0.0);
            assert_eq!(hit(w,1.0,x,27.0),Some(i));
            assert!(distance(&c,w,x-31.0,27.0,1.0)>0.0);
            assert!(distance(&c,w,x-31.0,27.0,0.0)<0.0);
        }
        assert_eq!(hit(w,0.0,553.0,27.0),None);
    }
    #[test] fn bounce_and_icon_focus_have_exact_endpoints() {
        assert_eq!(main_width(580.0,0.78),394.0);
        assert_eq!(bounce(0.78),6.0);
        assert_eq!(bounce(1.0),0.0);
        assert!(center(580.0,0.78,2)>center(580.0,1.0,2));
        assert_eq!(icon_alpha(0.0),0.0);
        assert_eq!(icon_alpha(1.0),1.0);
        assert_eq!(icon_blur_level(0.25),BLUR_LEVELS);
        assert_eq!(icon_blur_level(0.88),0);
        assert_eq!(icon_blur_level(1.0),0);
    }
    #[test] fn optimized_mask_matches_exhaustive_samples() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        for p in [0.1,0.42,0.65,0.78,0.82,1.0] {
            let (w,h)=(580,74);
            let scale=1.0;
            let center=[290.0,37.0];
            let rects=region(&c,580.0,p,(w,h),(scale,scale),center);
            for y in 0..h {for x in 0..w {
                let px=x as f32+0.5;
                let py=y as f32+0.5-center[1]+HEIGHT*0.5;
                let expected=distance(&c,580.0,px,py,p)<=-1.0;
                let actual=rects.iter().any(|r|x>=r[0]&&x<r[0]+r[2]&&y>=r[1]&&y<r[1]+r[3]);
                assert_eq!(actual,expected,"p={p} x={x} y={y}");
            }}
        }
    }
    #[test] fn mask_excludes_detached_gaps_at_fractional_scale() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        for s in [1.0_f32,1.2,1.5,2.0] {
            let d=((580.0*s).ceil() as i32,(54.0*s).ceil() as i32);
            let cx=d.0 as f32*0.5;let cy=d.1 as f32*0.5;
            let rects=region(&c,580.0,1.0,d,(s,s),[cx,cy]);
            let has=|x:i32,y:i32|rects.iter().any(|r|x>=r[0]&&x<r[0]+r[2]&&y>=r[1]&&y<r[1]+r[3]);
            let x=|v:f32|(cx+(v-290.0)*s).floor() as i32;
            assert!(has(x(553.0),cy as i32));
            assert!(!has(x(522.0),cy as i32));
        }
    }
}
