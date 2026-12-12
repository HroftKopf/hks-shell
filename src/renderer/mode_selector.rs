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
// Reference-derived tracks, normalized to the 215 ms target. The original
// recording contains repeated frames and camera motion; these are fitted
// approximations, not exact measurements. The three lobes move independently.
fn track_width(p:f32)->f32 {
    if p<=0.15 {return 0.0+(20.0)*smooth(0.0,0.15,p);}
    if p<=0.3 {return 20.0+(106.0)*smooth(0.15,0.3,p);}
    if p<=0.43 {return 126.0+(76.0)*smooth(0.3,0.43,p);}
    if p<=0.55 {return 202.0+(2.0)*smooth(0.43,0.55,p);}
    if p<=0.74 {return 204.0+(-18.0)*smooth(0.55,0.74,p);}
    if p<=1.0 {return 186.0+(0.0)*smooth(0.74,1.0,p);}
    186.0
}
fn track_x0(p:f32)->f32 {
    if p<=0.15 {return -107.0+(-3.0)*smooth(0.0,0.15,p);}
    if p<=0.3 {return -110.0+(-29.0)*smooth(0.15,0.3,p);}
    if p<=0.43 {return -139.0+(-16.0)*smooth(0.3,0.43,p);}
    if p<=0.55 {return -155.0+(1.0)*smooth(0.43,0.55,p);}
    if p<=0.68 {return -154.0+(4.0)*smooth(0.55,0.68,p);}
    if p<=0.83 {return -150.0+(-2.0)*smooth(0.68,0.83,p);}
    if p<=1.0 {return -152.0+(1.0)*smooth(0.83,1.0,p);}
    -151.0
}
fn track_x1(p:f32)->f32 {
    if p<=0.15 {return -65.0+(-3.0)*smooth(0.0,0.15,p);}
    if p<=0.3 {return -68.0+(-29.0)*smooth(0.15,0.3,p);}
    if p<=0.43 {return -97.0+(-6.0)*smooth(0.3,0.43,p);}
    if p<=0.55 {return -103.0+(8.0)*smooth(0.43,0.55,p);}
    if p<=0.66 {return -95.0+(14.0)*smooth(0.55,0.66,p);}
    if p<=0.76 {return -81.0+(-4.0)*smooth(0.66,0.76,p);}
    if p<=0.89 {return -85.0+(-6.0)*smooth(0.76,0.89,p);}
    if p<=1.0 {return -91.0+(2.0)*smooth(0.89,1.0,p);}
    -89.0
}
fn track_x2(p:f32)->f32 {
    if p<=0.15 {return -27.0+(-3.0)*smooth(0.0,0.15,p);}
    if p<=0.3 {return -30.0+(-20.0)*smooth(0.15,0.3,p);}
    if p<=0.43 {return -50.0+(-1.0)*smooth(0.3,0.43,p);}
    if p<=0.55 {return -51.0+(9.0)*smooth(0.43,0.55,p);}
    if p<=0.7 {return -42.0+(24.0)*smooth(0.55,0.7,p);}
    if p<=0.81 {return -18.0+(-3.0)*smooth(0.7,0.81,p);}
    if p<=0.92 {return -21.0+(-8.0)*smooth(0.81,0.92,p);}
    if p<=1.0 {return -29.0+(2.0)*smooth(0.92,1.0,p);}
    -27.0
}
fn track_rad1(p:f32)->f32 {
    if p<=0.38 {return 20.0+(1.0)*smooth(0.0,0.38,p);}
    if p<=0.58 {return 21.0+(5.5)*smooth(0.38,0.58,p);}
    if p<=1.0 {return 26.5+(0.0)*smooth(0.58,1.0,p);}
    26.5
}
fn track_rad2(p:f32)->f32 {
    if p<=0.38 {return 17.0+(1.0)*smooth(0.0,0.38,p);}
    if p<=0.58 {return 18.0+(5.0)*smooth(0.38,0.58,p);}
    if p<=0.72 {return 23.0+(3.5)*smooth(0.58,0.72,p);}
    if p<=1.0 {return 26.5+(0.0)*smooth(0.72,1.0,p);}
    26.5
}

pub fn main_width(w:f32,p:f32)->f32 {w-track_width(p)*unit(w)}
pub fn center(w:f32,p:f32,i:usize)->f32 {
    w+(match i {0=>track_x0(p),1=>track_x1(p),_=>track_x2(p)})*unit(w)
}
pub fn radius(w:f32,p:f32,i:usize)->f32 {
    (match i {0=>26.5,1=>track_rad1(p),_=>track_rad2(p)})*unit(w)
}
fn neck(w:f32,p:f32,i:usize)->f32 {
    let (a,b)=match i {0=>(0.22,0.43),1=>(0.46,0.62),_=>(0.59,0.75)};
    28.0*unit(w)*(1.0-smooth(a,b,p))
}
pub fn icon_alpha(p:f32,i:usize)->f32 {
    let lag=i as f32*0.035;
    smooth(0.39+lag,0.72+lag,p)
}
pub fn icon_blur_level(p:f32,i:usize)->u8 {
    let lag=i as f32*0.035;
    ((1.0-smooth(0.53+lag,0.86+lag,p))*BLUR_LEVELS as f32).round() as u8
}
pub fn input_right(w:f32,p:f32)->f32 {main_width(w,p)-10.0}
pub fn hit(w:f32,p:f32,x:f32,y:f32)->Option<usize> {
    if p<0.82 {return None;}
    (0..3).find(|&i| (x-center(w,p,i)).hypot(y-HEIGHT*0.5)<=radius(w,p,i))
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
    for i in 0..3 {d=union(d,(x-center(w,p,i)).hypot(y-HEIGHT*0.5)-radius(w,p,i),neck(w,p,i));}
    let mix=smooth(0.0,0.22,p);
    // Intersect the liquid silhouette with the original 54px height.
    // Smooth union can otherwise inflate the necks vertically.
    (old+(d-old)*mix).max((y-HEIGHT*0.5).abs()-HEIGHT*0.5)
}
/// Conservative surface-local pixel mask; run-length rows permit multiple
/// disjoint intervals as the necks break. No transparent gap is clickable.
pub fn region(curve:&Curve,w:f32,p:f32,dest:(i32,i32),scale:(f32,f32),center_xy:[f32;2])->Vec<[i32;4]> {
    let (dw,dh)=dest;let (sx,sy)=scale;let [cx,cy]=center_xy;
    if dw<=0||dh<=0||w<=0.0||sx<=0.0||sy<=0.0 {return Vec::new();}
    let pad=20.0;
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
    #[test] fn independent_bounce_and_icon_focus() {
        let w=580.0;
        assert_eq!(main_width(w,1.0),394.0);
        assert!(main_width(w,0.55)<394.0);
        assert!(center(w,0.66,1)>center(w,1.0,1));
        assert!(center(w,0.70,2)>center(w,1.0,2));
        assert!(center(w,0.92,2)<center(w,1.0,2));
        for i in 0..3 {
            assert_eq!(radius(w,1.0,i),26.5);
            assert_eq!(icon_alpha(0.0,i),0.0);
            assert_eq!(icon_alpha(1.0,i),1.0);
            assert_eq!(icon_blur_level(0.48,i),BLUR_LEVELS);
            assert_eq!(icon_blur_level(1.0,i),0);
        }
    }
    #[test] fn necks_separate_from_left_to_right() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        let w=580.0;
        let between=|p:f32,i:usize| (center(w,p,i)+center(w,p,i+1))*0.5;
        let p=0.48;
        let gap=(main_width(w,p)+center(w,p,0)-radius(w,p,0))*0.5;
        assert!(distance(&c,w,gap,27.0,p)>0.0);
        assert!(distance(&c,w,between(p,0),27.0,p)<0.0);
        let p=0.62;
        assert!(distance(&c,w,between(p,0),27.0,p)>0.0);
        assert!(distance(&c,w,between(p,1),27.0,p)<0.0);
        let p=0.76;
        assert!(distance(&c,w,between(p,1),27.0,p)>0.0);
    }
    #[test] fn liquid_never_exceeds_search_row_height() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        for frame in 0..=100 {
            let p=frame as f32/100.0;
            for x in (0..=600).step_by(2) {
                for y in [-4.0,-0.01,HEIGHT+0.01,HEIGHT+4.0] {
                    assert!(distance(&c,580.0,x as f32,y,p)>0.0,
                            "frame={frame} x={x} y={y}");
                }
            }
        }
    }
    #[test] fn optimized_mask_matches_exhaustive_samples() {
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        for p in [0.1,0.30,0.43,0.48,0.62,0.70,0.76,1.0] {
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
