//! Shared liquid mode-selector geometry in logical pixels.
//! Keep the constants and distance law in glass.wgsl in sync.
use crate::geometry::Curve;
pub const HEIGHT: f32 = 54.0;
pub const DURATION: f32 = 0.717;
pub const BLUR_LEVELS:u8=6;

fn smooth(a:f32,b:f32,x:f32)->f32 {
    let t=((x-a)/(b-a)).clamp(0.0,1.0); t*t*(3.0-2.0*t)
}
pub fn unit(w:f32)->f32 {(w/580.0).clamp(0.0,1.0)}
// Reference-derived tracks, normalized to the 717 ms target. The original
// recording contains repeated frames and camera motion; these are fitted
// approximations, not exact measurements. The three lobes move independently.
// Monotone cubic Hermite tracks with shared tangents: no stops at interior knots.
fn raw_width(p:f32)->f32 {
    if p<=0.15 {let u=((p-0.0)/0.15).clamp(0.0,1.0);return 0.0+u*(0.0+u*(26.3492063+u*-6.3492063));}
    if p<=0.3 {let u=((p-0.15)/0.15).clamp(0.0,1.0);return 20.0+u*(33.6507937+u*(154.932992+u*-82.5837857));}
    if p<=0.43 {let u=((p-0.3)/0.13).clamp(0.0,1.0);return 126.0+u*(82.9966979+u*(57.8457866+u*-64.8424845));}
    if p<=0.55 {let u=((p-0.43)/0.12).clamp(0.0,1.0);return 202.0+u*(3.8407547+u*(-1.6815093+u*-0.1592453));}
    if p<=0.74 {let u=((p-0.55)/0.19).clamp(0.0,1.0);return 204.0+u*(0.0+u*(-54.0+u*36.0));}
    if p<=1.0 {let u=((p-0.74)/0.26).clamp(0.0,1.0);return 186.0+u*(0.0+u*(0.0+u*0.0));}
    186.0
}
fn raw_x0(p:f32)->f32 {
    if p<=0.15 {let u=((p-0.0)/0.15).clamp(0.0,1.0);return -107.0+u*(0.0+u*(-3.5625+u*0.5625));}
    if p<=0.3 {let u=((p-0.15)/0.15).clamp(0.0,1.0);return -110.0+u*(-5.4375+u*(-53.6828673+u*30.1203673));}
    if p<=0.43 {let u=((p-0.3)/0.13).clamp(0.0,1.0);return -139.0+u*(-19.4498484+u*(-9.1003033+u*12.5501516));}
    if p<=0.55 {let u=((p-0.43)/0.12).clamp(0.0,1.0);return -155.0+u*(0.0+u*(1.4381779+u*-0.4381779));}
    if p<=0.68 {let u=((p-0.55)/0.13).clamp(0.0,1.0);return -154.0+u*(1.691974+u*(8.6160521+u*-6.308026));}
    if p<=0.83 {let u=((p-0.68)/0.15).clamp(0.0,1.0);return -150.0+u*(0.0+u*(-6.0+u*4.0));}
    if p<=1.0 {let u=((p-0.83)/0.17).clamp(0.0,1.0);return -152.0+u*(0.0+u*(3.0+u*-2.0));}
    -151.0
}
fn raw_x1(p:f32)->f32 {
    if p<=0.15 {let u=((p-0.0)/0.15).clamp(0.0,1.0);return -65.0+u*(0.0+u*(-3.5625+u*0.5625));}
    if p<=0.3 {let u=((p-0.15)/0.15).clamp(0.0,1.0);return -68.0+u*(-5.4375+u*(-65.1084682+u*41.5459682));}
    if p<=0.43 {let u=((p-0.3)/0.13).clamp(0.0,1.0);return -97.0+u*(-9.5476609+u*(1.0953218+u*2.4523391));}
    if p<=0.55 {let u=((p-0.43)/0.12).clamp(0.0,1.0);return -103.0+u*(0.0+u*(13.4522293+u*-5.4522293));}
    if p<=0.66 {let u=((p-0.55)/0.11).clamp(0.0,1.0);return -95.0+u*(9.6687898+u*(22.6624204+u*-18.3312102));}
    if p<=0.76 {let u=((p-0.66)/0.1).clamp(0.0,1.0);return -81.0+u*(0.0+u*(-7.7275542+u*3.7275542));}
    if p<=0.89 {let u=((p-0.76)/0.13).clamp(0.0,1.0);return -85.0+u*(-5.5541796+u*(-6.8916409+u*6.4458204));}
    if p<=1.0 {let u=((p-0.89)/0.11).clamp(0.0,1.0);return -91.0+u*(0.0+u*(6.0+u*-4.0));}
    -89.0
}
fn raw_x2(p:f32)->f32 {
    if p<=0.15 {let u=((p-0.0)/0.15).clamp(0.0,1.0);return -27.0+u*(0.0+u*(-3.7826087+u*0.7826087));}
    if p<=0.3 {let u=((p-0.15)/0.15).clamp(0.0,1.0);return -30.0+u*(-5.2173913+u*(-47.4287189+u*32.6461102));}
    if p<=0.43 {let u=((p-0.3)/0.13).clamp(0.0,1.0);return -50.0+u*(-1.851632+u*(0.7032641+u*0.148368));}
    if p<=0.55 {let u=((p-0.43)/0.12).clamp(0.0,1.0);return -51.0+u*(0.0+u*(14.9066874+u*-5.9066874));}
    if p<=0.7 {let u=((p-0.55)/0.15).clamp(0.0,1.0);return -42.0+u*(15.1166407+u*(41.7667185+u*-32.8833593));}
    if p<=0.81 {let u=((p-0.7)/0.11).clamp(0.0,1.0);return -18.0+u*(0.0+u*(-4.6363636+u*1.6363636));}
    if p<=0.92 {let u=((p-0.81)/0.11).clamp(0.0,1.0);return -21.0+u*(-4.3636364+u*(-15.2727273+u*11.6363636));}
    if p<=1.0 {let u=((p-0.92)/0.08).clamp(0.0,1.0);return -29.0+u*(0.0+u*(6.0+u*-4.0));}
    -27.0
}
fn raw_rad1(p:f32)->f32 {
    if p<=0.38 {let u=((p-0.0)/0.38).clamp(0.0,1.0);return 20.0+u*(0.0+u*(1.0042805+u*-0.0042805));}
    if p<=0.58 {let u=((p-0.38)/0.2).clamp(0.0,1.0);return 21.0+u*(1.0503787+u*(14.3992427+u*-9.9496213));}
    if p<=1.0 {let u=((p-0.58)/0.42).clamp(0.0,1.0);return 26.5+u*(0.0+u*(0.0+u*0.0));}
    26.5
}
fn raw_rad2(p:f32)->f32 {
    if p<=0.38 {let u=((p-0.0)/0.38).clamp(0.0,1.0);return 17.0+u*(0.0+u*(1.0250896+u*-0.0250896));}
    if p<=0.58 {let u=((p-0.38)/0.2).clamp(0.0,1.0);return 18.0+u*(1.0394265+u*(7.921147+u*-3.9605735));}
    if p<=0.72 {let u=((p-0.58)/0.14).clamp(0.0,1.0);return 23.0+u*(3.5+u*(3.5+u*-3.5));}
    if p<=1.0 {let u=((p-0.72)/0.28).clamp(0.0,1.0);return 26.5+u*(0.0+u*(0.0+u*0.0));}
    26.5
}

// Small symmetric temporal filter removes acceleration spikes between knots.
fn track_width(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_width(p-h)*0.25+raw_width(p)*0.5+raw_width(p+h)*0.25)
}
fn track_x0(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_x0(p-h)*0.25+raw_x0(p)*0.5+raw_x0(p+h)*0.25)
}
fn track_x1(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_x1(p-h)*0.25+raw_x1(p)*0.5+raw_x1(p+h)*0.25)
}
fn track_x2(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_x2(p-h)*0.25+raw_x2(p)*0.5+raw_x2(p+h)*0.25)
}
fn track_rad1(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_rad1(p-h)*0.25+raw_rad1(p)*0.5+raw_rad1(p+h)*0.25)
}
fn track_rad2(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    (raw_rad2(p-h)*0.25+raw_rad2(p)*0.5+raw_rad2(p+h)*0.25)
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
    smooth(0.50+lag,0.83+lag,p)
}
pub fn icon_blur_level(p:f32,i:usize)->u8 {
    let lag=i as f32*0.035;
    ((1.0-smooth(0.60+lag,0.91+lag,p))*BLUR_LEVELS as f32).round() as u8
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
            assert_eq!(icon_alpha(0.50,i),0.0);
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
