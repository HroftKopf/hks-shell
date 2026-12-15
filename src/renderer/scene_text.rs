//! Shared font system/atlas; separate prepared renderer per ordered text draw.
use super::{
    hierarchy::{BOLD_LEFT, COMPACT_WRAP, Label, Rect, SceneIcon},
    scale::RenderContext,
};
use glyphon::{
    Attrs, Buffer, Cache, Color, CustomGlyph, Family, FontSystem, Metrics, Resolution, Shaping,
    SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};
pub struct SceneText {
    fonts: FontSystem,
    swash: SwashCache,
    atlas: TextAtlas,
    viewport: Viewport,
    slots: Vec<TextRenderer>,
    shapes: Vec<(String, [u32; 6], Buffer)>,
    icons: super::IconCache,
}
impl SceneText {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let mut fonts = FontSystem::new();
        fonts
            .db_mut()
            .load_font_data(include_bytes!("../../assets/fonts/Inter-Bold.ttf").to_vec());
        let cache = Cache::new(device);
        // The scene's UNORM targets store UI colors directly (sRGB values),
        // like the analytic panels. Do not linearize colored glyphs twice.
        let color_mode = if format.is_srgb() {
            glyphon::ColorMode::Accurate
        } else {
            glyphon::ColorMode::Web
        };
        Self {
            fonts,
            swash: SwashCache::new(),
            atlas: TextAtlas::with_color_mode(device, queue, &cache, format, color_mode),
            viewport: Viewport::new(device, &cache),
            slots: Vec::new(),
            shapes: Vec::new(),
            icons: super::IconCache::default(),
        }
    }
    pub fn start(&mut self, queue: &wgpu::Queue, context: RenderContext) {
        self.viewport.update(
            queue,
            Resolution {
                width: context.buffer.0,
                height: context.buffer.1,
            },
        );
    }
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: usize,
        label: &Label,
        clip: Rect,
        context: RenderContext,
    ) -> bool {
        let Some(bounds) = label.rect.intersect(clip) else {
            return false;
        };
        let [x, y, w, h] = label.rect.0;
        if w <= 0.0 || h <= 0.0 || label.font_size <= 0.0 {
            return false;
        }
        let [sx, sy] = context.raster_scale();
        let [bx, by, bw, bh] = bounds.0;
        let key = [
            w.to_bits(),
            h.to_bits(),
            label.font_size.to_bits(),
            u32::from(label.align_right),
            u32::from(label.input_caret.is_some()),
            u32::from(label.row_align),
        ];
        while self.slots.len() <= index {
            self.slots.push(TextRenderer::new(
                &mut self.atlas,
                device,
                wgpu::MultisampleState::default(),
                None,
            ));
            self.shapes.push((
                String::new(),
                [0; 6],
                Buffer::new(&mut self.fonts, Metrics::new(16.0, 22.0)),
            ));
        }
        let (cached_text, cached_key, buffer) = &mut self.shapes[index];
        let compact = label.row_align == COMPACT_WRAP;
        let line_height = label.font_size * if compact { 1.20 } else { 1.35 };
        if *cached_key != key || *cached_text != label.text {
            *buffer = Buffer::new(&mut self.fonts, Metrics::new(label.font_size, line_height));
            buffer.set_size(Some(w), Some(h));
            if label.input_caret.is_some() || (label.row_align != 0 && !compact) {
                buffer.set_wrap(glyphon::cosmic_text::Wrap::None);
            }
            buffer.set_text(
                &label.text,
                &Attrs::new().family(Family::Name("Inter")).weight(
                    if label.row_align == BOLD_LEFT {
                        glyphon::cosmic_text::Weight::BOLD
                    } else {
                        glyphon::cosmic_text::Weight::MEDIUM
                    },
                ),
                Shaping::Advanced,
                if label.row_align == 2 {
                    Some(glyphon::cosmic_text::Align::Center)
                } else if label.align_right || label.row_align == 3 {
                    Some(glyphon::cosmic_text::Align::Right)
                } else {
                    None
                },
            );
            buffer.shape_until_scroll(&mut self.fonts, false);
            *cached_key = key;
            cached_text.clone_from(&label.text);
        }
        let [red, green, blue, alpha] = label.color;
        // The input uses one shared centered line box for the placeholder,
        // typed text and caret. Scroll by measured glyph advance, not a
        // fixed character count. Ordinary labels keep their old layout.
        let (top, scroll, line_w) = if label.input_caret.is_some() {
            let line_w = buffer
                .layout_runs()
                .map(|run| run.line_w)
                .fold(0.0_f32, f32::max);
            (
                y + (h - label.font_size * 1.35) * 0.5,
                (line_w + 2.0 - w).max(0.0),
                line_w,
            )
        } else if label.row_align != 0 && !compact {
            (y + (h - line_height) * 0.5, 0.0, 0.0)
        } else {
            (y, 0.0, 0.0)
        };
        // IconCache reserves the final incomplete alpha bucket, so this
        // custom glyph ID cannot collide with a cached icon.
        const CARET_ID: u16 = u16::MAX;
        let caret = [CustomGlyph {
            id: CARET_ID,
            left: line_w + 0.3,
            top: (label.font_size * 1.35 - label.font_size * 1.15) * 0.5,
            width: 1.0,
            height: label.font_size * 1.15,
            color: Some(Color::rgba(red, green, blue, alpha)),
            snap_to_physical_pixel: true,
            metadata: 0,
        }];
        let custom_glyphs = if label.input_caret == Some(true) {
            &caret[..]
        } else {
            &[]
        };
        let area = TextArea {
            buffer: &*buffer,
            left: (x - scroll) * sx,
            top: top * sy,
            scale: sy,
            bounds: TextBounds {
                left: (bx * sx).ceil() as i32,
                top: (by * sy).ceil() as i32,
                right: ((bx + bw) * sx).floor() as i32,
                bottom: ((by + bh) * sy).floor() as i32,
            },
            default_color: Color::rgba(red, green, blue, alpha),
            custom_glyphs,
        };
        match self.slots[index].prepare_with_custom(
            device,
            queue,
            &mut self.fonts,
            &mut self.atlas,
            &self.viewport,
            [area],
            &mut self.swash,
            |req| {
                if req.id != CARET_ID {
                    return None;
                }
                Some(glyphon::RasterizedCustomGlyph {
                    data: vec![255; req.width as usize * req.height as usize],
                    content_type: glyphon::ContentType::Mask,
                })
            },
        ) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("event=scene_text_prepare_failed error={e:?}");
                false
            }
        }
    }
    pub fn prepare_icon(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: usize,
        icon: &SceneIcon,
        clip: Rect,
        context: RenderContext,
    ) -> bool {
        if icon.rect.intersect(clip).is_none() {
            return false;
        }
        let [_, _, w, h] = icon.rect.0;
        let limit = if icon.name.starts_with("wallpaper-editor:") {
            640.0
        } else {
            256.0
        };
        if w <= 0.0 || h <= 0.0 || w > limit || h > limit {
            return false;
        }
        let editor_path = icon
            .name
            .strip_prefix("wallpaper-editor:")
            .unwrap_or(&icon.name);
        let Some(base) = self.icons.id(editor_path) else {
            return false;
        };
        let [sx, sy] = context.raster_scale();
        let [px, py, pw, ph] = snap_icon(icon.rect, [sx, sy]);
        let [bx, by, bw, bh] = clip.0;
        while self.slots.len() <= index {
            self.slots.push(TextRenderer::new(
                &mut self.atlas,
                device,
                wgpu::MultisampleState::default(),
                None,
            ));
            self.shapes.push((
                String::new(),
                [0; 6],
                Buffer::new(&mut self.fonts, Metrics::new(16.0, 22.0)),
            ));
        }
        let empty = Buffer::new(&mut self.fonts, Metrics::new(16.0, 22.0));
        let glyph = [CustomGlyph {
            id: super::IconCache::compose(base, icon.opacity),
            left: 0.0,
            top: 0.0,
            width: pw,
            height: ph,
            color: None,
            snap_to_physical_pixel: true,
            metadata: 0,
        }];
        // Supply physical coordinates directly. Glyphon must not round the
        // fractional size a second time or crop its own antialiased edge.
        let area = TextArea {
            buffer: &empty,
            left: px,
            top: py,
            scale: 1.0,
            bounds: TextBounds {
                left: (bx * sx).ceil() as i32,
                top: (by * sy).ceil() as i32,
                right: ((bx + bw) * sx).floor() as i32,
                bottom: ((by + bh) * sy).floor() as i32,
            },
            default_color: Color::rgba(255, 255, 255, 255),
            custom_glyphs: &glyph,
        };
        let icons = &self.icons;
        match self.slots[index].prepare_with_custom(
            device,
            queue,
            &mut self.fonts,
            &mut self.atlas,
            &self.viewport,
            [area],
            &mut self.swash,
            |req| icons.rasterize(req),
        ) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("event=scene_icon_prepare_failed error={e:?}");
                false
            }
        }
    }
    pub fn draw(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        if let Err(e) = self.slots[index].render(&self.atlas, &self.viewport, pass) {
            log::warn!("event=scene_text_render_failed error={e:?}");
        }
    }
    pub fn finish(&mut self, used: usize) {
        self.slots.truncate(used.max(128));
        self.shapes.truncate(used.max(128));
        self.atlas.trim();
    }
}

// Snap the origin and the extent independently; the same logical icon size
// must produce one atlas size even if successive rows land at different
// fractional positions.
fn snap_icon(rect: Rect, scale: [f32; 2]) -> [f32; 4] {
    let [x, y, w, h] = rect.0;
    let [sx, sy] = scale;
    let pw = (w * sx).round().max(1.0);
    let ph = (h * sy).round().max(1.0);
    [
        ((x + w * 0.5) * sx - pw * 0.5).round(),
        ((y + h * 0.5) * sy - ph * 0.5).round(),
        pw,
        ph,
    ]
}
#[cfg(test)]
mod icon_pixel_tests {
    use super::*;
    #[test]
    fn stable_pixel_size_and_center() {
        for scale in [1.0, 1.1, 1.2, 1.25, 1.5, 2.0] {
            let size = 24.75 * 1.15;
            for row in 0..17 {
                let y = 12.3 + row as f32 * 34.5;
                let [x, p_y, w, h] = snap_icon(Rect([15.3, y, size, size]), [scale, scale]);
                assert_eq!(w, (size * scale).round());
                assert_eq!(w, h);
                assert_eq!(x, x.round());
                assert_eq!(p_y, p_y.round());
                assert!((p_y + h * 0.5 - (y + size * 0.5) * scale).abs() <= 0.501);
            }
        }
    }
}
