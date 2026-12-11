//! One outline for the GPU material and compositor blur. Based on the
//! approved V3 prototype: integrate a smoothstep ramp in curvature, normalize
//! by vertical extent, anchor the extreme right/left tips. No ellipse stretch.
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
    // Unit outward normal (x, y), support distance, padding.
    pub planes: [[f32; 4]; PLANES],
}

// Preserve the approved 55px search bar (0.5px inset on each edge).
// The legacy configuration value 25 maps to its 27px vertical corner extent.
const REFERENCE_RADIUS: f32 = 27.0;
const LEGACY_RADIUS: f32 = 25.0;

/// Smoothly scale the approved compact shadow from actual displayed area.
/// Inputs are logical pixels, excluding the transparent shadow margin.
/// Returns opacity, Gaussian sigma, and downward offset.
pub fn shadow_profile(width: f32, height: f32, opacity: f32, sigma: f32, offset: f32) -> [f32;3] {
    let area_scale = ((width.max(1.0)*height.max(1.0))/(580.0*55.0)).sqrt();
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
    fn ramp(smoothing: f32) -> f64 {
        let s = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.56 };
        0.85*f64::from(s)
    }

    /// The approved compact V3 curve, unchanged.
    pub fn new(smoothing: f32) -> Self {
        Self::integrate(Self::ramp(smoothing),0.0,None)
    }

    /// Keep the compact corner's horizontal/vertical extents, while easing
    /// into a vertical straight side whenever there is room for one.
    /// No mode flags: the ramp grows continuously with straight-side length.
    pub fn for_panel(smoothing: f32, width: f32, height: f32, radius: f32) -> Self {
        let reference = Self::new(smoothing);
        let (_,hh,r) = reference.panel(width,height,radius);
        let side = (2.0*(hh-r)).max(0.0);
        let t = (side/28.0).clamp(0.0,1.0);
        let blend = f64::from(t*t*t*(t*(t*6.0-15.0)+10.0));
        let original = Self::ramp(smoothing);
        if blend <= 0.0 || original <= 0.0 { return reference; }
        let symmetric = original.min(0.5);
        let f = original+(symmetric-original)*blend;
        let g = symmetric*blend;
        // Anisotropic normalization preserves the agreed bounding box. It
        // does not change the zero curvature at either straight-edge join.
        Self::integrate(f,g,Some(reference.span))
    }

    fn integrate(f: f64, g: f64, fixed_span: Option<f32>) -> Self {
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
        let span = fixed_span.unwrap_or((x/y) as f32);
        let x_scale = fixed_span.map(|v|f64::from(v)/x).unwrap_or(1.0/y);
        let mut planes = [[0.0; 4]; PLANES];
        for i in 0..PLANES {
            let a = [points[i][0]*x_scale, 1.0-points[i][1]/y];
            let b = [points[i+1][0]*x_scale, 1.0-points[i+1][1]/y];
            let dx = b[0]-a[0];
            let dy = b[1]-a[1];
            let len = dx.hypot(dy);
            let nx = -dy/len;
            let ny = dx/len;
            planes[i] = [nx as f32, ny as f32, (nx*a[0]+ny*a[1]) as f32, 0.0];
        }
        Self { span, planes }
    }

    /// Same corner extents at every height, bounded by the collapsed bar.
    /// Only undersized surfaces need further clamping. The existing config
    /// value 25 keeps the approved 27px corner without a config migration.
    pub fn panel(&self, width: f32, height: f32, radius: f32) -> (f32,f32,f32) {
        let hw = (width*0.5-0.5).max(0.5);
        let hh = (height*0.5-0.5).max(0.5);
        let nominal = if radius.is_finite() { radius } else { LEGACY_RADIUS };
        let r = (nominal * REFERENCE_RADIUS / LEGACY_RADIUS)
            .clamp(0.5, REFERENCE_RADIUS)
            .min(hh)
            .min(hw/self.span);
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
    fn v3_reference_and_circle() {
        assert!((Curve::new(0.0).span-1.0).abs()<0.00001);
        assert!((Curve::new(0.56).span-1.4539547).abs()<0.00001);
        assert!(Curve::new(1.0).span > Curve::new(0.56).span);
    }
    #[test]
    fn region_is_symmetric_and_inside_at_multiple_scales() {
        let c = Curve::new(0.56);
        for (w,h) in [(580,55),(580,102),(580,410),(120,55)] {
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
    fn side_easing_preserves_corner_extents_and_compact_reference() {
        for smooth in [0.0,0.15,0.56,0.8,1.0] {
            let reference=Curve::new(smooth);
            for configured in [10.0,20.0,25.0,35.0] {
                let (_,_,r)=reference.panel(580.0,55.0,configured);
                for height in [55.0,56.0,58.0,65.0,90.0,124.0,177.0,601.0,720.0] {
                    let c=Curve::for_panel(smooth,580.0,height,configured);
                    let (_,_,er)=c.panel(580.0,height,configured);
                    assert_eq!(r,er);
                    assert_eq!(reference.span,c.span);
                    assert!(c.planes.iter().flatten().all(|v|v.is_finite()));
                }
            }
        }
        let reference=Curve::new(0.56);
        let compact=Curve::for_panel(0.56,580.0,55.0,25.0);
        assert_eq!(reference.planes,compact.planes);
        let full=Curve::for_panel(0.56,580.0,200.0,25.0);
        let (_,_,r)=full.panel(580.0,200.0,25.0);
        assert_eq!(r,27.0);
        assert!((r*full.span-39.25678).abs()<0.001);
        assert!(full.planes[0][0]<0.001);
        assert!(full.planes[PLANES-1][1]<0.001);
        assert!(full.planes[PLANES-1][1] < reference.planes[PLANES-1][1]);
    }

    #[test]
    fn shadow_scales_continuously_with_current_area() {
        let base=shadow_profile(580.0,55.0,0.12,14.0,3.0);
        assert_eq!(base,[0.12,14.0,3.0]);
        let mut last=base;
        for h in 56..=720 {
            let next=shadow_profile(580.0,h as f32,0.12,14.0,3.0);
            assert!(next[0]<=last[0] && next[1]>=last[1] && next[2]>=last[2]);
            assert!((next[1]-last[1]).abs()<0.1);
            assert!(next[1]<=MAX_SHADOW_SIGMA && next[2]<=MAX_SHADOW_OFFSET);
            last=next;
        }
        assert!(shadow_profile(800.0,55.0,0.12,14.0,3.0)[1]>base[1]);
        assert_eq!(shadow_profile(580.0,600.0,0.0,14.0,3.0)[0],0.0);
    }

    #[test]
    fn all_panel_heights_keep_blur_and_input_inside_glass() {
        // 55px search bar; intermediate frames; one to ten result rows;
        // extra heights for wrapped calculator answers.
        let heights=[55,56,58,65,75,90,100,124,177,230,283,336,389,442,495,548,601,660,720];
        for height in heights {
            for scale in [1.0_f32,1.2,1.5,2.0] {
                for smooth in [0.0,0.56,1.0] {
                    let w=(580.0*scale).round()/scale;
                    let h=(height as f32*scale).round()/scale;
                    let pad=(SHADOW_PAD as f32*scale).round()/scale;
                    let c=Curve::for_panel(smooth,w,h,25.0);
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
        let c=Curve::new(0.56);
        let pad=SHADOW_PAD;
        let rects=c.region_padded((580.0,55.0),(580+2*pad,55+2*pad),(1.0,1.0),25.0,pad as f32);
        assert!(!rects.is_empty());
        for [x,y,w,h] in rects {
            assert!(x>=pad && y>=pad && x+w<=580+pad && y+h<=55+pad);
        }
    }
    #[test]
    fn animation_transform_stays_inside_destination() {
        let c=Curve::new(0.56);
        let rects=c.region((580.0,55.0),(601,57),(0.998,0.986),25.0);
        assert!(!rects.is_empty());
        for [x,y,w,h] in rects {
            assert!(x>=0 && y>=0 && x+w<=601 && y+h<=57);
        }
    }
}
