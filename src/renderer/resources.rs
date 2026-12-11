//! Bounded exact-key geometry cache; never quantizes the approved contour.
use crate::geometry::Curve;
use std::collections::VecDeque;
const CAPACITY:usize=64;
#[derive(Default)]
pub struct CurveCache { entries:VecDeque<([u32;3],Curve)> }
impl CurveCache {
    pub fn get(&mut self, transition:f32,radius:f32,height:f32)->Curve {
        let key=[transition.to_bits(),radius.to_bits(),height.to_bits()];
        if let Some(i)=self.entries.iter().position(|(k,_)|*k==key) {
            let item=self.entries.remove(i).unwrap();
            let curve=item.1.clone();
            self.entries.push_back(item);
            return curve;
        }
        let curve=Curve::for_height(transition,radius,height);
        if self.entries.len()>=CAPACITY {self.entries.pop_front();}
        self.entries.push_back((key,curve.clone()));
        curve
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn exact_and_bounded() {
        let mut c=CurveCache::default();
        for h in 54..200 {
            let a=c.get(1.0,27.0,h as f32);
            let b=Curve::for_height(1.0,27.0,h as f32);
            assert_eq!(a.planes,b.planes);
            assert_eq!(a.span,b.span);
        }
        assert_eq!(c.entries.len(),CAPACITY);
        assert_eq!(c.get(1.0,27.0,199.0).planes,c.entries.back().unwrap().1.planes);
    }
}
