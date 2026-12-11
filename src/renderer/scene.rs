//! Presentation state sampled by the existing renderer.
//! No changes to drawing order, coordinate calibration or frame scheduling.
//! This is the first seam for a future scene/layer abstraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Presentation {
    pub scale: [f32;2],
    pub opacity: f32,
}
impl Default for Presentation {
    fn default() -> Self {
        Self { scale: [1.0,1.0], opacity: 1.0 }
    }
}
impl Presentation {
    /// Preserve the existing alpha-change notification for cached mode icons.
    pub fn update(&mut self, sx:f32, sy:f32, opacity:f32) -> bool {
        let changed=(self.opacity-opacity).abs()>f32::EPSILON;
        self.scale=[sx,sy];
        self.opacity=opacity;
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_preserves_existing_change_semantics() {
        let mut p=Presentation::default();
        assert_eq!(p.scale,[1.0,1.0]);
        assert!(!p.update(0.98,0.97,1.0));
        assert_eq!(p.scale,[0.98,0.97]);
        assert!(p.update(0.98,0.97,0.4));
        assert!(!p.update(0.95,0.9,0.4));
        assert!(p.update(1.0,1.0,1.0));
        assert_eq!(p,Presentation::default());
    }
}
