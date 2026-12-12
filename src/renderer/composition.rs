//! Ordered composition for the existing launcher backend.
//! Glyph commands preserve insertion order and are lowered into one Glyphon
//! batch. Analytic glass/shape rendering remains one fullscreen command.
use glyphon::TextArea;
use super::layers::{TextLayer, IconLayer};

pub enum GlyphCommand<'a> {
    Text(TextLayer<'a>),
    Icon(IconLayer<'a>),
}

pub struct GlyphBatch<'a> {
    areas: Vec<TextArea<'a>>,
}
impl<'a> GlyphBatch<'a> {
    pub fn new() -> Self {
        Self { areas: Vec::with_capacity(10) }
    }
    pub fn push(&mut self, command: GlyphCommand<'a>) {
        self.areas.push(match command {
            GlyphCommand::Text(layer) => layer.into_area(),
            GlyphCommand::Icon(layer) => layer.into_area(),
        });
    }
    pub fn into_areas(self) -> Vec<TextArea<'a>> { self.areas }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind { Analytic, Glyphs }
pub const LAUNCHER_PASSES: [PassKind;2] = [PassKind::Analytic, PassKind::Glyphs];

/// A raster-space placement within a target. Viewport and scissor use the
/// same rectangle, as in the approved launcher renderer. A future backend
/// can place several separately prepared batches in distinct rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterPlacement {
    pub origin: [u32;2],
    pub size: [u32;2],
}
impl RasterPlacement {
    pub fn panel(size:(u32,u32), pad:u32) -> Self {
        Self { origin:[pad,pad], size:[size.0,size.1] }
    }
    pub fn apply(self, pass:&mut wgpu::RenderPass<'_>) {
        let [x,y]=self.origin;
        let [w,h]=self.size;
        pass.set_viewport(x as f32,y as f32,w as f32,h as f32,0.0,1.0);
        pass.set_scissor_rect(x,y,w,h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_order_is_background_then_glyphs() {
        assert_eq!(LAUNCHER_PASSES,[PassKind::Analytic,PassKind::Glyphs]);
    }
    #[test]
    fn placement_preserves_legacy_padded_viewport() {
        assert_eq!(RasterPlacement::panel((696,65),115),
            RasterPlacement{origin:[115,115],size:[696,65]});
        assert_eq!(RasterPlacement::panel((580,54),0),
            RasterPlacement{origin:[0,0],size:[580,54]});
    }
}

// The launcher uses a specialized analytic layer for its glass, shadow and
// internal controls, followed by ordered text/icon commands. Generic windows
// lower LayerNode commands through GroupRenderer; both preserve paint order.
