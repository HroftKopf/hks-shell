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
