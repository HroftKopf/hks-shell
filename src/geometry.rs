//! One outline for the GPU material and compositor blur. Based on the
//! approved Spotlight HTML: symmetric curvature ramps with a true circular
//! middle arc. Normalize isotropically, preserving the configured arc radius.
pub const PLANES: usize = 128;
/// Transparent margin for client-side shadow, in logical pixels.
// Dynamic shadow: 3.25 * maximum sigma (25) + maximum offset (7) < 96.
pub const SHADOW_PAD: i32 = 96;
pub const MAX_SHADOW_SIGMA: f32 = 25.0;
pub const MAX_SHADOW_OFFSET: f32 = 7.0;
const STEPS: usize = 512;

#[derive(Clone)]
pub struct Curve {
    pub span: f32,
    // Vertical corner extent per unit of actual circular arc radius.
    extent_per_radius: f32,
    // Fixed design-space corner extent, computed once from the compact bar.
    corner_extent: f32,
    // Unit outward normal (x, y), support distance, padding.
    pub planes: [[f32; 4]; PLANES],
}

const DEFAULT_CORNER_RADIUS: f32 = COMPACT_HEIGHT * 0.5;
// Shared logical height, with a 0.5px inset on both sides.
pub const COMPACT_HEIGHT: f32 = 54.0;
const COMPACT_EXTENT: f32 = COMPACT_HEIGHT * 0.5;

/// Smoothly scale the approved compact shadow from actual displayed area.
/// Inputs are logical pixels, excluding the transparent shadow margin.
/// Returns opacity, Gaussian sigma, and downward offset.
pub fn shadow_profile(width: f32, height: f32, opacity: f32, sigma: f32, offset: f32) -> [f32;3] {
    let area_scale = ((width.max(1.0)*height.max(1.0))/(580.0*COMPACT_HEIGHT)).sqrt();
    let t = ((area_scale-1.0)/2.2).clamp(0.0,1.0);
    let ease = t*t*(3.0-2.0*t);
    let opacity = if opacity.is_finite() {opacity.clamp(0.0,1.0)} else {0.16};
    let sigma = if sigma.is_finite() {sigma.clamp(1.0,18.0)} else {14.0};
    let offset = if offset.is_finite() {offset.clamp(0.0,5.0)} else {4.0};
    [opacity*(1.0-0.18*ease),
     (sigma+7.0*ease).min(MAX_SHADOW_SIGMA),
     (offset+2.0*ease).min(MAX_SHADOW_OFFSET)]
}

impl Curve {
    fn smoothing(s: f32) -> f64 {
        f64::from(if s.is_finite() {s.clamp(0.0,1.0)} else {0.64})
    }

    /// One symmetric Spotlight corner for every panel height. Radius now
    /// means total corner extent, including the curvature transitions.
    #[cfg(test)]
    pub fn fixed(smoothing: f32, radius: f32) -> Self {
        Self::fixed_at_scale(smoothing,radius,1.0)
    }

    #[cfg(test)]
    pub fn fixed_at_scale(smoothing: f32, radius: f32, render_scale: f32) -> Self {
        Self::for_height(smoothing,radius,render_scale,COMPACT_HEIGHT)
    }

    /// Preserve the compact horizontal transition and circular arc. Smooth
    /// only the last portion of the arc into the newly available straight
    /// vertical side, without changing its horizontal extent.
    pub fn for_height(smoothing: f32, radius: f32, render_scale: f32, height: f32) -> Self {
        let f=0.45*Self::smoothing(smoothing);
        let scale=render_scale.max(0.001);
        let compact_half=(COMPACT_HEIGHT*scale).round()/scale*0.5;
        let nominal=if radius.is_finite() {radius} else {DEFAULT_CORNER_RADIUS};
        let extent=nominal.clamp(0.5,COMPACT_EXTENT).min(compact_half);
        let available=(height*0.5-compact_half).max(0.0);
        let t=(available/(COMPACT_EXTENT*0.35)).clamp(0.0,1.0);
        let blend=t*t*(3.0-2.0*t);
        let mut curve=Self::integrate(f,0.0);
        curve.corner_extent=extent;
        if f>0.0 && available>0.0 {
            // Use twice the horizontal ramp's angular budget for the side
            // splice: its previous subpixel horizontal deficit was too small.
            // Keep the original arc and horizontal join untouched.
            let delta=std::f64::consts::FRAC_PI_2*f/(1.0-f*0.5)*f64::from(blend);
            curve=Self::splice_side(f,delta,extent,available);
        }
        curve
    }

    /// The circular portion ends with a vertical tangent. Replace its last
    /// delta radians with a quintic deficit x_end-x(y). Match position,
    /// slope and curvature at the circular join and zero slope/curvature
    /// at the vertical line. The horizontal extent never changes.
    fn splice_side(f: f64, mut delta: f64, extent: f32, available: f32) -> Self {
        let base=Self::integrate(f,0.0);
        let radius=1.0/f64::from(base.extent_per_radius);
        // A 50% extension of the remaining circular arc's vertical span.
        // Limit it to the straight side already available in this frame.
        delta=delta.min((2.0*f64::from(available)/(radius*f64::from(extent))).clamp(0.0,1.0).asin());
        if delta<1e-5 {
            let mut curve=base;
            curve.corner_extent=extent;
            return curve;
        }
        let l0=radius*delta.sin();
        let l=1.5*l0;
        let extra=l-l0;
        let deficit=radius*2.0*(delta*0.5).sin().powi(2);
        let m=delta.tan()*l/deficit;
        let k=l*l/(radius*delta.cos().powi(3)*deficit);
        // P(u)=a*u^3+b*u^4+c*u^5 with P(1)=1, P'(1)=m, P''(1)=k.
        let c=(k-6.0*m+12.0)*0.5;
        let b=m-3.0-2.0*c;
        let a=1.0-b-c;
        let (points,x,y)=Self::sample(f,0.0);
        let span=x/y;
        let mut normalized=[[0.0_f64;2];PLANES+1];
        for (idx,p) in points.iter().enumerate() {
            let px=p[0]/y;
            let py=p[1]/y;
            let remaining=(1.0-py).max(0.0);
            if remaining<l0 {
                let u=(remaining/l0).clamp(0.0,1.0);
                let poly=u*u*u*(a+b*u+c*u*u);
                normalized[idx]=[span-deficit*poly,(1.0+extra-l*u)/(1.0+extra)];
            } else {
                normalized[idx]=[px,py/(1.0+extra)];
            }
        }
        // Keep both axes in the same units; the additional vertical extent
        // changes only the side splice. The unmodified arc is not stretched.
        for p in &mut normalized {p[0]/=1.0+extra;}
        let mut curve=Self::from_points(&normalized,span/(1.0+extra),f64::from(base.extent_per_radius)*(1.0+extra));
        curve.corner_extent=(f64::from(extent)*(1.0+extra)) as f32;
        curve
    }

    fn sample(f: f64, g: f64) -> ([[f64;2];PLANES+1],f64,f64) {
        let mut points = [[0.0_f64; 2]; PLANES + 1];
        let (mut x, mut y) = (0.0, 0.0);
        for i in 0..STEPS {
            let t = (i as f64 + 0.5) / STEPS as f64;
            let area = if t < f {
                let z = t / f;
                f * (z*z*z - 0.5*z*z*z*z)
            } else if g > 0.0 && t > 1.0-g {
                let z = (1.0-t)/g;
                1.0-(f+g)/2.0-g*(z*z*z-0.5*z*z*z*z)
            } else {
                t - f/2.0
            };
            let a = std::f64::consts::FRAC_PI_2 * area / (1.0-(f+g)/2.0);
            x += a.cos() / STEPS as f64;
            y += a.sin() / STEPS as f64;
            if (i+1) % (STEPS/PLANES) == 0 {
                points[(i+1)/(STEPS/PLANES)] = [x,y];
            }
        }
        (points,x,y)
    }

    fn integrate(f: f64, g: f64) -> Self {
        let (mut points,x,y)=Self::sample(f,g);
        for p in &mut points {p[0]/=y;p[1]/=y;}
        Self::from_points(&points,x/y,y*std::f64::consts::FRAC_PI_2/(1.0-(f+g)/2.0))
    }

    fn from_points(points:&[[f64;2];PLANES+1],span:f64,extent_per_radius:f64) -> Self {
        let mut planes = [[0.0; 4]; PLANES];
        for i in 0..PLANES {
            let a = [points[i][0], 1.0-points[i][1]];
            let b = [points[i+1][0], 1.0-points[i+1][1]];
            let dx = b[0]-a[0];
            let dy = b[1]-a[1];
            let len = dx.hypot(dy);
            let nx = -dy/len;
            let ny = dx/len;
            planes[i] = [nx as f32, ny as f32, (nx*a[0]+ny*a[1]) as f32, 0.0];
        }
        Self { span:span as f32, extent_per_radius:extent_per_radius as f32, corner_extent: 0.0, planes }
    }

    /// Only the straight side lengths change during normal panel resizing.
    /// Defensive clamp is solely for surfaces smaller than the compact bar.
    pub fn panel(&self, width: f32, height: f32, _radius: f32) -> (f32,f32,f32) {
        let hw = (width*0.5-0.5).max(0.5);
        let hh = (height*0.5).max(0.5);
        let r = self.corner_extent.min(hh).min(hw/self.span);
        (hw,hh,r)
    }

    /// Rightmost extent at an absolute y from panel centre. Intersect the same
    /// support half-planes used in WGSL, not an independent ellipse.
    fn extent(&self, hw: f32, hh: f32, r: f32, y: f32) -> f32 {
        if y > hh { return 0.0; }
        let qy = y-(hh-r);
        if qy <= 0.0 { return hw; }
        let mut x = self.span*r;
        for &[nx,ny,b,_] in &self.planes {
            if nx > 1e-8 {
                x = x.min((b*r-ny*qy)/nx);
            }
        }
        (hw-self.span*r+x).clamp(0.0,hw)
    }

    /// Surface-local integer rectangles, conservatively INSIDE the outline.
    /// Adjacent equal-width scanlines are coalesced. The viewport and intro
    /// transform are accounted for before rasterization.
    #[cfg(test)]
    pub fn region(&self, design: (f32,f32), dest: (i32,i32), scale: (f32,f32), radius: f32) -> Vec<[i32;4]> {
        self.region_padded(design, dest, scale, radius, 0.0)
    }

    /// Same shape in a surface with a transparent shadow margin. `pad` is
    /// the actual physical padding converted back to design coordinates.
    pub fn region_padded(&self, design: (f32,f32), dest: (i32,i32), scale: (f32,f32), radius: f32, pad: f32) -> Vec<[i32;4]> {
        let (w,h) = design;
        let (dw,dh) = dest;
        if dw <= 0 || dh <= 0 || w <= 0.0 || h <= 0.0 { return Vec::new(); }
        let (hw,hh,r) = self.panel(w,h,radius);
        let viewport_x = dw as f32/(w+2.0*pad);
        let viewport_y = dh as f32/(h+2.0*pad);
        let sx = scale.0 * viewport_x;
        let sy = scale.1 * viewport_y;
        let cx = dw as f32*0.5;
        let cy = pad*viewport_y+h*0.5*sy;
        let mut out: Vec<[i32;4]> = Vec::new();
        for row in 0..dh {
            let y = ((row as f32-cy).abs().max((row as f32+1.0-cy).abs()))/sy;
            if y > hh { continue; }
            let x = self.extent(hw,hh,r,y)*sx;
            let left = (cx-x).ceil().max(0.0) as i32;
            let right = (cx+x).floor().min(dw as f32) as i32;
            if right <= left { continue; }
            if let Some(last) = out.last_mut()
                && last[0] == left && last[2] == right-left && last[1]+last[3] == row
            {
                last[3] += 1;
            } else {
                out.push([left,row,right-left,1]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_corner_has_symmetric_curvature_ramps() {
        let c=Curve::fixed(0.56,27.0);
        assert!(c.span>1.0);
        assert!((c.corner_extent-27.0).abs()<0.001);
        assert!(c.corner_extent/c.extent_per_radius>25.0);
        assert!(c.planes[0][0]<0.001);
        assert!(c.planes[PLANES-1][1]>0.001);
        let expanded=Curve::for_height(0.56,27.0,1.0,100.0);
        assert!((expanded.span*expanded.corner_extent-c.span*c.corner_extent).abs()<0.001);
        assert!((expanded.corner_extent/expanded.extent_per_radius-c.corner_extent/c.extent_per_radius).abs()<0.001);
        assert!(expanded.planes[PLANES-1][1]<0.001);
        let circle=Curve::fixed(0.0,25.0);
        assert!((circle.corner_extent-25.0).abs()<0.001);
    }
    #[test]
    fn region_is_symmetric_and_inside_at_multiple_scales() {
        let c = Curve::fixed(0.56,25.0);
        for (w,h) in [(580,54),(580,102),(580,410),(120,54)] {
            let (hw,hh,r)=c.panel(w as f32,h as f32,25.0);
            let rects=c.region((w as f32,h as f32),(w,h),(1.0,1.0),25.0);
            assert!(!rects.is_empty());
            for [x,y,rw,rh] in rects {
                assert_eq!(2*x+rw,w);
                assert!(x>=0 && y>=0 && x+rw<=w && y+rh<=h);
                for yy in [y as f32,(y+rh) as f32] {
                    let dy=(yy-h as f32/2.0).abs();
                    assert!(dy<=hh+1e-4);
                    let edge=c.extent(hw,hh,r,dy);
                    assert!(((x as f32-w as f32/2.0).abs())<=edge+1e-3);
                }
            }
        }
    }
    #[test]
    fn same_corner_shape_and_extent_at_every_height() {
        for smoothing in [0.0,0.15,0.56,1.0] {
            for radius in [10.0,25.0,27.0,35.0] {
                let c=Curve::fixed(smoothing,radius);
                let (hw,hh,r)=c.panel(580.0,54.0,radius);
                for h in 54..=720 {
                    let (ew,eh,er)=c.panel(580.0,h as f32,radius);
                    assert_eq!(hw,ew);
                    assert_eq!(r,er);
                    for n in 0..=16 {
                        let y=r*n as f32/16.0;
                        assert!((c.extent(hw,hh,r,hh-y)-c.extent(ew,eh,er,eh-y)).abs()<0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn fractional_scale_does_not_morph_corner() {
        for scale in [1.0_f32,1.1,1.2,1.25,1.5,2.0] {
            let c=Curve::fixed_at_scale(0.56,27.0,scale);
            let (_,_,r)=c.panel(580.0,(54.0*scale).round()/scale,28.0);
            for h in 54..=720 {
                let (_,_,next)=c.panel(580.0,(h as f32*scale).round()/scale,28.0);
                assert_eq!(r,next);
            }
        }
    }

    #[test]
    fn side_ramp_appears_gradually_without_radius_change() {
        let compact=Curve::for_height(0.56,27.0,1.0,54.0);
        let mut previous=compact.corner_extent;
        for h in 55..=100 {
            let c=Curve::for_height(0.56,27.0,1.0,h as f32);
            assert!((c.span*c.corner_extent-compact.span*compact.corner_extent).abs()<0.001);
            assert!((c.corner_extent/c.extent_per_radius-compact.corner_extent/compact.extent_per_radius).abs()<0.001);
            assert!(c.corner_extent<=h as f32*0.5);
            assert!(c.corner_extent>=previous-1e-5);
            previous=c.corner_extent;
        }
        let a=Curve::for_height(0.0,27.0,1.0,54.0);
        let b=Curve::for_height(0.0,27.0,1.0,100.0);
        assert_eq!(a.planes,b.planes);
    }

    #[test]
    fn longer_side_splice_stays_convex_and_preserves_arc() {
        for step in 0..=100 {
            let smooth=step as f32/100.0;
            let base=Curve::for_height(smooth,27.0,1.0,54.0);
            for h in 54..=110 {
                let c=Curve::for_height(smooth,27.0,1.0,h as f32);
                assert!((c.span*c.corner_extent-base.span*base.corner_extent).abs()<0.001);
                assert!((c.corner_extent/c.extent_per_radius-base.corner_extent/base.extent_per_radius).abs()<0.001);
                assert!(c.corner_extent<=h as f32*0.5+0.001);
                for pair in c.planes.windows(2) {
                    let [a,b]=[pair[0],pair[1]];
                    assert!(a[0]*b[1]-a[1]*b[0]<=1e-5);
                }
            }
        }
        let c=Curve::for_height(0.64,27.0,1.0,100.0);
        assert!(c.corner_extent>33.0);
    }

    #[test]
    fn shadow_scales_continuously_with_current_area() {
        let base=shadow_profile(580.0,54.0,0.12,14.0,3.0);
        assert_eq!(base,[0.12,14.0,3.0]);
        let mut last=base;
        for h in 55..=720 {
            let next=shadow_profile(580.0,h as f32,0.12,14.0,3.0);
            assert!(next[0]<=last[0] && next[1]>=last[1] && next[2]>=last[2]);
            assert!((next[1]-last[1]).abs()<0.1);
            assert!(next[1]<=MAX_SHADOW_SIGMA && next[2]<=MAX_SHADOW_OFFSET);
            last=next;
        }
        assert!(shadow_profile(800.0,54.0,0.12,14.0,3.0)[1]>base[1]);
        assert_eq!(shadow_profile(580.0,600.0,0.0,14.0,3.0)[0],0.0);
    }

    #[test]
    fn all_panel_heights_keep_blur_and_input_inside_glass() {
        // 54px search bar; intermediate frames; one to ten result rows;
        // extra heights for wrapped calculator answers.
        let heights=[54,55,56,65,75,90,100,124,177,230,283,336,389,442,495,548,601,660,720];
        for height in heights {
            for scale in [1.0_f32,1.2,1.5,2.0] {
                for smooth in [0.0,0.56,1.0] {
                    let w=(580.0*scale).round()/scale;
                    let h=(height as f32*scale).round()/scale;
                    let pad=(SHADOW_PAD as f32*scale).round()/scale;
                    let c=Curve::for_height(smooth,27.0,scale,h);
                    let (hw,hh,r)=c.panel(w,h,25.0);
                    let dest=(580+2*SHADOW_PAD,height+2*SHADOW_PAD);
                    let rects=c.region_padded((w,h),dest,(1.0,1.0),25.0,pad);
                    assert!(!rects.is_empty());
                    let vx=dest.0 as f32/(w+2.0*pad);
                    let vy=dest.1 as f32/(h+2.0*pad);
                    for [x,y,rw,rh] in rects {
                        assert!(rw>0 && rh>0);
                        assert_eq!(2*x+rw,dest.0);
                        for yy in [y as f32,(y+rh) as f32] {
                            let dy=(yy/vy-pad-h*0.5).abs();
                            assert!(dy<=hh+1e-3);
                            let extent=c.extent(hw,hh,r,dy.min(hh));
                            assert!((x as f32-dest.0 as f32*0.5).abs()/vx<=extent+1e-3);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shadow_tail_fits_surface_padding() {
        assert!(SHADOW_PAD as f32 >= 3.25*MAX_SHADOW_SIGMA+MAX_SHADOW_OFFSET);
    }
    #[test]
    fn padded_region_excludes_shadow_margin() {
        let c=Curve::fixed(0.56,25.0);
        let pad=SHADOW_PAD;
        let rects=c.region_padded((580.0,54.0),(580+2*pad,54+2*pad),(1.0,1.0),25.0,pad as f32);
        assert!(!rects.is_empty());
        for [x,y,w,h] in rects {
            assert!(x>=pad && y>=pad && x+w<=580+pad && y+h<=54+pad);
        }
    }
    #[test]
    fn animation_transform_stays_inside_destination() {
        let c=Curve::fixed(0.56,25.0);
        let rects=c.region((580.0,54.0),(601,57),(0.998,0.986),25.0);
        assert!(!rects.is_empty());
        for [x,y,w,h] in rects {
            assert!(x>=0 && y>=0 && x+w<=601 && y+h<=57);
        }
    }
}
