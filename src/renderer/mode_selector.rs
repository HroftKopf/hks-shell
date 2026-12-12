//! Shared liquid mode-selector geometry in logical pixels.
//! Keep the constants and distance law in glass.wgsl in sync.
use crate::geometry::Curve;
pub const HEIGHT: f32 = 54.0;
pub const DURATION: f32 = 0.490;
// Opt-in diagnostic only: freeze the morph at a reproducible phase.
pub fn debug_phase()->Option<f32>{
    std::env::var("HKS_MODE_DEBUG_PHASE").ok()?.parse::<f32>().ok().filter(|v|v.is_finite()).map(|v|v.clamp(0.0,1.0))
}
pub const BLUR_LEVELS:u8=6;

fn smooth(a:f32,b:f32,x:f32)->f32 {
    let t=((x-a)/(b-a)).clamp(0.0,1.0); t*t*(3.0-2.0*t)
}
pub fn unit(w:f32)->f32 {(w/580.0).clamp(0.0,1.0)}
// Approved V14 preview: shape-preserving cubic tracks and temporal filter.
fn raw_width(p:f32)->f32 {
    if p<=0.15 {let q=((p-0.0)/0.15).clamp(0.0,1.0);return 0.0+q*(0.0+q*(26.3492063+q*-6.3492063));}
    if p<=0.3 {let q=((p-0.15)/0.15).clamp(0.0,1.0);return 20.0+q*(33.6507937+q*(154.932992+q*-82.5837857));}
    if p<=0.43 {let q=((p-0.3)/0.13).clamp(0.0,1.0);return 126.0+q*(82.9966979+q*(57.8457866+q*-64.8424845));}
    if p<=0.55 {let q=((p-0.43)/0.12).clamp(0.0,1.0);return 202.0+q*(3.8407547+q*(-1.6815093+q*-0.1592453));}
    if p<=0.74 {let q=((p-0.55)/0.19).clamp(0.0,1.0);return 204.0+q*(0.0+q*(-54.0+q*36.0));}
    if p<=1.0 {let q=((p-0.74)/0.26).clamp(0.0,1.0);return 186.0+q*(0.0+q*(0.0+q*0.0));}
    186.0
}
fn raw_x0(p:f32)->f32 {
    if p<=0.15 {let q=((p-0.0)/0.15).clamp(0.0,1.0);return -107.0+q*(0.0+q*(-3.5625+q*0.5625));}
    if p<=0.3 {let q=((p-0.15)/0.15).clamp(0.0,1.0);return -110.0+q*(-5.4375+q*(-53.6828673+q*30.1203673));}
    if p<=0.43 {let q=((p-0.3)/0.13).clamp(0.0,1.0);return -139.0+q*(-19.4498484+q*(-9.1003033+q*12.5501516));}
    if p<=0.55 {let q=((p-0.43)/0.12).clamp(0.0,1.0);return -155.0+q*(0.0+q*(1.4381779+q*-0.4381779));}
    if p<=0.68 {let q=((p-0.55)/0.13).clamp(0.0,1.0);return -154.0+q*(1.691974+q*(8.6160521+q*-6.308026));}
    if p<=0.83 {let q=((p-0.68)/0.15).clamp(0.0,1.0);return -150.0+q*(0.0+q*(-6.0+q*4.0));}
    if p<=1.0 {let q=((p-0.83)/0.17).clamp(0.0,1.0);return -152.0+q*(0.0+q*(0.2645833+q*0.7354167));}
    -151.0
}
fn raw_x1(p:f32)->f32 {
    if p<=0.15 {let q=((p-0.0)/0.15).clamp(0.0,1.0);return -65.0+q*(0.0+q*(-3.5625+q*0.5625));}
    if p<=0.3 {let q=((p-0.15)/0.15).clamp(0.0,1.0);return -68.0+q*(-5.4375+q*(-65.1084682+q*41.5459682));}
    if p<=0.43 {let q=((p-0.3)/0.13).clamp(0.0,1.0);return -97.0+q*(-9.5476609+q*(1.0953218+q*2.4523391));}
    if p<=0.55 {let q=((p-0.43)/0.12).clamp(0.0,1.0);return -103.0+q*(0.0+q*(13.4522293+q*-5.4522293));}
    if p<=0.66 {let q=((p-0.55)/0.11).clamp(0.0,1.0);return -95.0+q*(9.6687898+q*(22.6624204+q*-18.3312102));}
    if p<=0.76 {let q=((p-0.66)/0.1).clamp(0.0,1.0);return -81.0+q*(0.0+q*(-7.7275542+q*3.7275542));}
    if p<=0.89 {let q=((p-0.76)/0.13).clamp(0.0,1.0);return -85.0+q*(-5.5541796+q*(-6.8916409+q*6.4458204));}
    if p<=1.0 {let q=((p-0.89)/0.11).clamp(0.0,1.0);return -91.0+q*(0.0+q*(0.7564103+q*1.2435897));}
    -89.0
}
fn raw_x2(p:f32)->f32 {
    if p<=0.15 {let q=((p-0.0)/0.15).clamp(0.0,1.0);return -27.0+q*(0.0+q*(-3.7826087+q*0.7826087));}
    if p<=0.3 {let q=((p-0.15)/0.15).clamp(0.0,1.0);return -30.0+q*(-5.2173913+q*(-47.4287189+q*32.6461102));}
    if p<=0.43 {let q=((p-0.3)/0.13).clamp(0.0,1.0);return -50.0+q*(-1.851632+q*(0.7032641+q*0.148368));}
    if p<=0.55 {let q=((p-0.43)/0.12).clamp(0.0,1.0);return -51.0+q*(0.0+q*(14.9066874+q*-5.9066874));}
    if p<=0.7 {let q=((p-0.55)/0.15).clamp(0.0,1.0);return -42.0+q*(15.1166407+q*(41.7667185+q*-32.8833593));}
    if p<=0.81 {let q=((p-0.7)/0.11).clamp(0.0,1.0);return -18.0+q*(0.0+q*(-4.6363636+q*1.6363636));}
    if p<=0.92 {let q=((p-0.81)/0.11).clamp(0.0,1.0);return -21.0+q*(-4.3636364+q*(-15.2727273+q*11.6363636));}
    if p<=1.0 {let q=((p-0.92)/0.08).clamp(0.0,1.0);return -29.0+q*(0.0+q*(0.708134+q*1.291866));}
    -27.0
}
fn track_width(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    raw_width(p-h)*0.25+raw_width(p)*0.5+raw_width(p+h)*0.25
}
fn track_x0(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    raw_x0(p-h)*0.25+raw_x0(p)*0.5+raw_x0(p+h)*0.25
}
fn track_x1(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    raw_x1(p-h)*0.25+raw_x1(p)*0.5+raw_x1(p+h)*0.25
}
fn track_x2(p:f32)->f32 {
    let h=0.045*smooth(0.0,0.12,p)*smooth(0.0,0.12,1.0-p);
    raw_x2(p-h)*0.25+raw_x2(p)*0.5+raw_x2(p+h)*0.25
}
pub fn main_width(w:f32,p:f32)->f32 {w-track_width(p)*unit(w)}
pub fn center(w:f32,p:f32,i:usize)->f32 {
    w+(match i {0=>track_x0(p),1=>track_x1(p),_=>track_x2(p)})*unit(w)
}
// The leading lobe briefly narrows horizontally as it is pulled away,
// while the trailing lobes start flattened and inflate independently.
// Both axes settle to the original V14 endpoints, with no vertical overshoot.
pub fn radius_y(p:f32,i:usize)->f32 {
    match i {
        0=>27.0-1.6*smooth(0.22,0.40,p)*(1.0-smooth(0.43,0.68,p)),
        1=>20.0+7.0*smooth(0.34,0.66,p),
        _=>17.0+10.0*smooth(0.40,0.78,p),
    }
}
pub fn radius_x(w:f32,p:f32,i:usize)->f32 {
    let v=match i {
        0=>26.5-3.5*smooth(0.18,0.43,p)*(1.0-smooth(0.43,0.70,p)),
        1=>29.0-7.5*smooth(0.22,0.52,p)+5.0*smooth(0.52,0.80,p),
        _=>29.5-10.5*smooth(0.28,0.60,p)+7.5*smooth(0.60,0.91,p),
    };
    v*unit(w)
}
fn deformation(p:f32,i:usize)->f32 {
    let delay=i as f32*0.055;
    smooth(0.13+delay,0.34+delay,p)*(1.0-smooth(0.52+delay,0.86+delay,p))
}
// The horizontal mapping is strictly monotone: no fold or sharp join at the
// centre. Negative q faces the preceding element; positive q faces the next.
// A broad shoulder and a slightly pointed, rounded leading cap emerge from
// the cubic/quartic warp, rather than a pair of different half-ellipses.
fn lobe_field(x:f32,c:f32,rx:f32,ry:f32,amount:f32)->f32 {
    let q=(x-c)/rx;
    let u=q.clamp(-2.0,2.0);
    // Odd component changes the cap curvature; even component shifts the
    // left/right extent. Outside the useful interval continue monotonically.
    let warp=|v:f32| v+amount*(0.14*v*v+0.12*v*v*v);
    let z=warp(u)+(q-u)*(1.0+amount*(0.28*u+0.36*u*u));
    ry*ry*(1.0-z*z)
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
    if p<0.82 || w<=0.0 {return None;}
    (0..3).find(|&i| (y-HEIGHT*0.5).powi(2)<=lobe_field(
        x,center(w,p,i),radius_x(w,p,i).max(0.01),radius_y(p,i),deformation(p,i)))
}

// A packed one-dimensional squared-height field, shared by GPU and Wayland.
// 2048 samples fit in 8192 bytes of the existing uniform buffer. The field
// uses the V14 preview's exact squared-height smooth max and Gaussian profile,
// not a union of overlapping two-dimensional SDFs.
pub const PROFILE_VECS:usize=512;
const N:usize=PROFILE_VECS*4;
const PAD:f32=20.0;
pub type PackedProfile=[[f32;4];PROFILE_VECS];

fn capsule(x:f32,w:f32)->f32 {
    729.0-(27.0-x).max(x-(w-27.0)).max(0.0).powi(2)
}
// Shape the connected chain explicitly, rather than relying on ellipse
// overlap. Each half of a bridge is a quintic curve with horizontal
// tangent and zero second derivative at the shoulder and the valley.
// Blend back to the independent caps during the actual pinch-off.
fn quintic(t:f32)->f32 {
    let t=t.clamp(0.0,1.0);
    t*t*t*(10.0+t*(-15.0+6.0*t))
}
fn bridge_height(t:f32,left:f32,right:f32,valley:f32)->f32 {
    if t<0.5 {
        left+(valley-left)*quintic(t*2.0)
    } else {
        valley+(right-valley)*quintic((t-0.5)*2.0)
    }
}
fn shape_bridge(h:f32,x:f32,a:f32,b:f32,ra:f32,rb:f32,hold:f32)->f32 {
    if b<=a || x<=a || x>=b || hold<=0.0 {return h;}
    let t=(x-a)/(b-a);
    let valley=ra.min(rb)*0.68;
    let target=bridge_height(t,ra,rb,valley).powi(2);
    // C2 spatial window near both centers preserves the existing cap
    // tangent; the positive lift cannot cut into an existing shoulder.
    let window=quintic(t/0.18)*quintic((1.0-t)/0.18);
    let delta=target-h;
    let lift=if delta<=0.0 {0.0} else if delta<36.0 {
        delta*quintic(delta/36.0)
    } else {delta};
    h+lift*hold*window
}
fn smax(a:f32,b:f32,k:f32)->f32 {
    if k<0.00001{return a.max(b);}
    let h=(k-(a-b).abs()).max(0.0)/k;
    a.max(b)+h*h*k*0.25
}
pub fn profile(w:f32,p:f32)->PackedProfile {
    let p=if p>0.0 && p<1.0 {debug_phase().unwrap_or(p)} else {p};
    let step=(w+2.0*PAD)/(N-1) as f32;
    let width=main_width(w,p);
    let cs=[center(w,p,0),center(w,p,1),center(w,p,2)];
    let ry=[radius_y(p,0),radius_y(p,1),radius_y(p,2)];
    let rx=[0,1,2].map(|i|radius_x(w,p,i).max(0.01));
    let shape=[0,1,2].map(|i|deformation(p,i));
    // Keep the chain broad while the leading cap pulls away. The pairwise
    // necks then thin in sequence, instead of inheriting a narrow ellipse
    // intersection for the entire movement.
    let ranges=[(0.20,0.43),(0.46,0.68),(0.59,0.80)];
    let ks=ranges.map(|(a,b)|760.0*(1.0-smooth(a,b,p)));
    let m=smooth(0.0,0.22,p);
    // Explicit necks remain visible when the small trailing lobes move
    // apart faster than their radii grow. Release left to right.
    let hold=[
        1.0-smooth(0.52,0.66,p),
        1.0-smooth(0.63,0.80,p),
    ];
    let mut raw=[0.0_f32;N];
    for (j,v) in raw.iter_mut().enumerate(){
        let x=j as f32*step-PAD;
        let mut h=capsule(x,width);
        for i in 0..3{
            let lobe=lobe_field(x,cs[i],rx[i],ry[i],shape[i]);
            h=smax(h,lobe,ks[i]);
        }
        for i in 0..2 {
            h=shape_bridge(h,x,cs[i],cs[i+1],ry[i],ry[i+1],hold[i]);
        }
        // Smooth upper saturation, identical to V14. No hard Y intersection.
        if h>675.0 {
            let q=((h-675.0)/54.0).clamp(0.0,1.0);
            h=675.0+54.0*(q+q*q-q*q*q);
        }
        *v=((1.0-m)*capsule(x,w)+m*h).min(729.0);
    }
    // V14 sigma: 0.7 logical px at maximum (2.8 supersampled pixels).
    let sigma=0.9*(std::f32::consts::PI*p).sin().powi(2)/step;
    let mut out=[[0.0;4];PROFILE_VECS];
    if sigma>0.1 {
        let n=(4.0*sigma+0.5).floor() as isize;
        let weights:Vec<f32>=(-n..=n).map(|k|(-0.5*(k as f32/sigma).powi(2)).exp()).collect();
        let sum: f32=weights.iter().sum();
        for j in 0..N{
            let h: f32=weights.iter().enumerate().map(|(i,a)|{
                let k=(j as isize+i as isize-n).clamp(0,N as isize-1) as usize;
                raw[k]*a
            }).sum();
            out[j/4][j%4]=(h/sum).min(729.0);
        }
    } else {
        for j in 0..N{out[j/4][j%4]=raw[j];}
    }
    out
}
fn sample(profile:&PackedProfile,w:f32,x:f32)->f32{
    let q=((x+PAD)/(w+2.0*PAD)*(N-1) as f32).clamp(0.0,(N-1) as f32);
    let i=q.floor() as usize;let j=(i+1).min(N-1);
    let t=q-i as f32;
    profile[i/4][i%4]*(1.0-t)+profile[j/4][j%4]*t
}
// Conservative per-column region. Check both pixel edges and every intervening
// profile knot; linear interpolation cannot hide a smaller interior value.
// Merge adjacent columns with identical y/height into one protocol rectangle.
pub fn region(_curve:&Curve,w:f32,p:f32,dest:(i32,i32),scale:(f32,f32),center_xy:[f32;2])->Vec<[i32;4]>{
    let (dw,dh)=dest;let (sx,sy)=scale;let [cx,cy]=center_xy;
    if dw<=0||dh<=0||w<=0.0||sx<=0.0||sy<=0.0{return Vec::new();}
    let prof=profile(w,p);
    let step=(w+2.0*PAD)/(N-1) as f32;
    let mut out:Vec<[i32;4]>=Vec::new();
    let left=(cx-(w*0.5+PAD)*sx).floor().max(0.0) as i32;
    let right=(cx+(w*0.5+PAD)*sx).ceil().min(dw as f32) as i32;
    for x in left..right{
        let a=(x as f32-cx)/sx+w*0.5;
        let b=a+1.0/sx;
        let mut h=sample(&prof,w,a).min(sample(&prof,w,b));
        let first=((a+PAD)/step).ceil().max(0.0) as usize;
        let last=(((b+PAD)/step).floor().max(0.0) as usize).min(N-1);
        for j in first..=last{h=h.min(prof[j/4][j%4]);}
        if h<=0.0{continue;}
        let y0=(cy-h.sqrt()*sy).ceil().max(0.0) as i32;
        let y1=(cy+h.sqrt()*sy).floor().min(dh as f32) as i32;
        if y1<=y0{continue;}
        if let Some(q)=out.last_mut(){
            if q[0]+q[2]==x && q[1]==y0 && q[3]==y1-y0{q[2]+=1;continue;}
        }
        out.push([x,y0,1,y1-y0]);
    }
    out
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn explicit_chain_retains_necks_before_release(){
        let w=580.0;
        for p in [0.40,0.48,0.52] {
            let f=profile(w,p);
            for i in 0..2 {
                let x=(center(w,p,i)+center(w,p,i+1))*0.5;
                assert!(sample(&f,w,x)>100.0,"neck {i} at {p}");
            }
        }
        let f=profile(w,1.0);
        for x in [460.0,522.0] {assert!(sample(&f,w,x)<0.0);}
    }
    #[test] fn lobe_deforms_and_recovers(){
        let w=580.0;
        let p=0.40;
        let c=center(w,p,0);
        let rx=radius_x(w,p,0);
        let ry=radius_y(p,0);
        let a=deformation(p,0);
        assert!(a>0.5);
        let left=lobe_field(c-rx*0.7,c,rx,ry,a);
        let right=lobe_field(c+rx*0.7,c,rx,ry,a);
        assert!((left-right).abs()>10.0);
        assert_eq!(deformation(1.0,0),0.0);
        for i in 0..3{
            let c=center(w,1.0,i);
            let rx=radius_x(w,1.0,i);
            let ry=radius_y(1.0,i);
            assert!((lobe_field(c-rx,c,rx,ry,0.0)).abs()<0.01);
            assert!((lobe_field(c+rx,c,rx,ry,0.0)).abs()<0.01);
        }
    }
    #[test] fn endpoints_and_height(){
        let w=580.0;
        assert_eq!(main_width(w,0.0),580.0);
        assert_eq!(main_width(w,1.0),394.0);
        for i in 0..3{
            assert_eq!(center(w,1.0,i),429.0+62.0*i as f32);
            assert_eq!(radius_y(1.0,i),27.0);
            assert_eq!(radius_x(w,1.0,i),26.5);
            assert_eq!(icon_alpha(0.5,i),0.0);
            assert_eq!(icon_alpha(1.0,i),1.0);
            assert_eq!(icon_blur_level(1.0,i),0);
            assert_eq!(hit(w,1.0,center(w,1.0,i),27.0),Some(i));
        }
        assert_eq!(radius_y(0.0,1),20.0);
        assert_eq!(radius_y(0.0,2),17.0);
        for i in 0..=132{
            let p=i as f32/132.0;
            let f=profile(w,p);
            assert!(f.iter().flatten().all(|v|v.is_finite()&&*v<=729.0));
            assert!((sample(&f,w,100.0)-729.0).abs()<0.001);
        }
        let f=profile(w,1.0);
        for x in [398.0,460.0,522.0]{assert!(sample(&f,w,x)<0.0);}
    }
    #[test] fn mask_excludes_detached_gaps_at_fractional_scale(){
        let c=Curve::for_height(1.0,27.0,HEIGHT);
        for s in [1.0_f32,1.2,1.5,2.0]{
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
