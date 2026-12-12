//! Deterministic sampling in normalized time, independent of frame rate.
pub fn smoothstep(a:f32,b:f32,x:f32)->f32 {
    let t=((x-a)/(b-a)).clamp(0.0,1.0);
    t*t*(3.0-2.0*t)
}
pub fn keyframe(p: f32, kfs: &[(f32, f32)]) -> f32 {
    let p = p.clamp(0.0, 1.0);
    for w in kfs.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if p <= t1 {
            let local = if t1 > t0 { (p - t0) / (t1 - t0) } else { 1.0 };
            return v0 + (v1 - v0) * smoothstep(0.0, 1.0, local);
        }
    }
    kfs.last().map_or(1.0, |&(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn endpoints_and_midpoint() {
        let k=[(0.0,0.0),(1.0,1.0)];
        assert_eq!(keyframe(-1.0,&k),0.0);
        assert_eq!(keyframe(0.5,&k),0.5);
        assert_eq!(keyframe(2.0,&k),1.0);
    }
}

// A retargetable scalar track. Sampling uses elapsed time rather than frame count.
#[derive(Clone,Copy,Debug)]
pub struct Track {from:f32,to:f32,start:std::time::Instant,duration:std::time::Duration}
impl Track {
    pub fn new(from:f32,to:f32,start:std::time::Instant,duration:std::time::Duration)->Self {Self{from,to,start,duration}}
    pub fn sample(self,now:std::time::Instant)->(f32,bool) {
        let p=if self.duration.is_zero(){1.0}else{(now.saturating_duration_since(self.start).as_secs_f32()/self.duration.as_secs_f32()).clamp(0.0,1.0)};
        (self.from+(self.to-self.from)*smoothstep(0.0,1.0,p),p>=1.0)
    }
    #[allow(dead_code)]
    pub fn retarget(&mut self,to:f32,now:std::time::Instant,duration:std::time::Duration) {
        *self=Self::new(self.sample(now).0,to,now,duration);
    }
}
#[cfg(test)]
mod track_tests {
    use super::*;
    #[test] fn retarget_is_continuous() {
        let start=std::time::Instant::now();
        let duration=std::time::Duration::from_millis(200);
        let mut t=Track::new(0.0,1.0,start,duration);
        let mid=start+duration/2;
        assert_eq!(t.sample(mid),(0.5,false));
        t.retarget(0.0,mid,duration);
        assert_eq!(t.sample(mid),(0.5,false));
        assert_eq!(t.sample(mid+duration),(0.0,true));
    }
}

pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let bez = |a: f32, b: f32, u: f32| {
        let mu = 1.0 - u;
        3.0 * mu * mu * u * a + 3.0 * mu * u * u * b + u * u * u
    };
    let (mut lo, mut hi, mut u) = (0.0_f32, 1.0_f32, t);
    for _ in 0..20 {
        u = 0.5 * (lo + hi);
        if bez(x1, x2, u) < t {
            lo = u;
        } else {
            hi = u;
        }
    }
    bez(y1, y2, u)
}


// Shared normalized progress helper for launcher tracks.
pub fn progress(elapsed:f32,duration:f32)->f32 {(elapsed/duration).clamp(0.0,1.0)}
#[cfg(test)]
mod easing_tests {
    use super::*;
    #[test] fn original_bezier_endpoints() {
        assert!(cubic_bezier(0.22,0.61,0.36,1.0,0.0).abs()<0.00001);
        assert!((cubic_bezier(0.22,0.61,0.36,1.0,1.0)-1.0).abs()<0.00001);
    }
}

/// Exponential interpolation with a reference refresh rate. Splitting a time
/// interval into more frames does not change the remaining distance.
pub fn decay_step(reference_step:f32,reference_hz:f32,dt:f32)->f32 {
    if !dt.is_finite() || dt<=0.0 {return 0.0;}
    1.0-(1.0-reference_step.clamp(0.0,1.0)).powf(reference_hz.max(0.0)*dt)
}
#[cfg(test)]
mod decay_tests {
    use super::*;
    #[test] fn matches_reference_at_180hz(){assert!((decay_step(0.22,180.0,1.0/180.0)-0.22).abs()<0.00001);}
    #[test] fn independent_of_frame_partition(){for hz in [60.0,120.0,180.0,240.0] {let remaining=(1.0-decay_step(0.22,180.0,1.0/hz)).powf(hz/10.0);let expected=1.0-decay_step(0.22,180.0,0.1);assert!((remaining-expected).abs()<0.00001);}}
}
