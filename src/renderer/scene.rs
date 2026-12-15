//! Presentation state sampled by the existing renderer.
//! No changes to drawing order, coordinate calibration or frame scheduling.
//! This is the first seam for a future scene/layer abstraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Presentation {
    pub scale: [f32; 2],
    pub opacity: f32,
}
impl Default for Presentation {
    fn default() -> Self {
        Self {
            scale: [1.0, 1.0],
            opacity: 1.0,
        }
    }
}
// Immutable paint descriptions; sampled from current renderer state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionPaint {
    pub sel_top: f32,
    pub sel_height: f32,
    pub row_count: f32,
    pub sel_grow: f32,
    pub hover_top: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchPaint {
    pub caret_x: f32,
    pub caret_alpha: f32,
    pub mode_pos: f32,
    pub mode_stretch: f32,
    pub chip_width: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResultsPaint {
    pub scrollbar_top: f32,
    pub scrollbar_height: f32,
    pub scroll_offset: f32,
    pub reveal_t: f32,
    pub separator_top: f32,
    pub hide_bar_divider: f32,
    pub sb_track_top: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalculatorPaint {
    pub copy_hover: f32,
    pub calc_grow: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub selection: SelectionPaint,
    pub search: SearchPaint,
    pub results: ResultsPaint,
    pub calculator: CalculatorPaint,
    pub presentation: Presentation,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_presentation_is_opaque_and_unscaled() {
        let p = Presentation::default();
        assert_eq!(p.scale, [1.0, 1.0]);
        assert_eq!(p.opacity, 1.0);
    }
}
