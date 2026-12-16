//! Application icons: resolve a freedesktop icon name to a file, decode it
//! (SVG via resvg, raster via image), and rasterize on demand for glyphon's
//! custom-glyph mechanism (so icons ride the existing text pipeline).

use std::cell::RefCell;

const FULL_BUDGET: usize = 16 * 1024 * 1024;
const FADED_BUDGET: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct BitmapCache {
    entries: HashMap<(u16, u32, u32), Vec<u8>>,
    bytes: usize,
}
impl BitmapCache {
    fn get(&self, key: &(u16, u32, u32)) -> Option<&Vec<u8>> {
        self.entries.get(key)
    }
    fn insert(&mut self, key: (u16, u32, u32), data: &[u8], budget: usize) {
        if data.len() > budget {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.len();
        }
        if self.bytes.saturating_add(data.len()) > budget {
            self.entries.clear();
            self.bytes = 0;
        }
        self.bytes += data.len();
        self.entries.insert(key, data.to_vec());
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glyphon::{ContentType, RasterizeCustomGlyphRequest, RasterizedCustomGlyph};

/// Icon size (physical px) at the reference 1.2 output scale.
/// Normal and selected rows share the same 27 logical px icon.
/// NOTE: still fixed to the 1.2 scale — making these track the runtime
/// `Renderer::render_scale` is a separate follow-up (icon re-rasterization).
/// Kept here so the cache can be pre-rasterized at startup.
const RESULT_ICON_SIZES: [u32; 1] = [32];

/// A decoded icon source, rasterized on demand at the requested size.
pub enum IconSource {
    // Keep the inline cache entry small for PNG, bitmap and mode variants.
    Svg(Box<resvg::usvg::Tree>),
    Raster(image::RgbaImage),
    /// Original file bytes after warming a large launcher icon. Decode only
    /// on a size miss, without depending on the theme file still existing.
    Png(Box<[u8]>),
    /// Cached padded Gaussian variant of a mode icon (no duplicate SVG tree).
    ModeBlur {
        base: u16,
        level: u8,
    },
}

/// Number of opacity levels a glyph id can encode (bucket `BUCKETS-1` = fully
/// opaque). Used by the list stagger-reveal to fade result icons in: a color
/// glyph's alpha can't be set via glyphon's TextArea, so each (icon, opacity)
/// pair is its own glyph id, rasterized by scaling the full-alpha bitmap.
pub const ALPHA_BUCKETS: u16 = 12;

/// Persistent icon cache. Both the freedesktop lookup+decode AND the resvg
/// rasterization are expensive (some SVGs take 70-450 ms to render!), so we do
/// each once and reuse. Lives in `App` (not the per-show `Renderer`) so nothing
/// is redone when the launcher is closed and reopened; pre-warmed at startup.
#[derive(Default)]
pub struct IconCache {
    /// name → resolved base id (or `None` for a cached miss).
    ids: HashMap<String, Option<u16>>,
    /// Icon sources, indexed by the base ids above.
    sources: Vec<IconSource>,
    /// Full-alpha rasterized premultiplied-RGBA bitmaps keyed by (base, w, h).
    /// `RefCell` so `rasterize` can fill it behind a shared borrow (glyphon's
    /// callback only gives us `&self`).
    full: RefCell<BitmapCache>,
    /// Straight RGBA atlas variants keyed by (composed glyph id, w, h).
    /// A fade reuses the filtered bitmap and scales alpha only.
    faded: RefCell<BitmapCache>,
}

impl IconCache {
    /// Payload accounting only. Excludes SVG trees, allocator overhead and GPU atlas.
    pub fn report_memory(&self, phase: &str) {
        if std::env::var_os("HKS_MEMORY_PROFILE").is_none() {
            return;
        }
        let full = self.full.borrow();
        let faded = self.faded.borrow();
        let decoded_raster_bytes: usize = self
            .sources
            .iter()
            .map(|s| match s {
                IconSource::Raster(img) => img.as_raw().len(),
                _ => 0,
            })
            .sum();
        let png_bytes: usize = self
            .sources
            .iter()
            .map(|s| match s {
                IconSource::Png(data) => data.len(),
                _ => 0,
            })
            .sum();
        let svg_count = self
            .sources
            .iter()
            .filter(|s| matches!(s, IconSource::Svg(_)))
            .count();
        eprintln!(
            "[memory] {phase} icons names={} sources={} svg={} decoded_raster_bytes={} png_bytes={png_bytes} full_entries={} full_bytes={} faded_entries={} faded_bytes={}",
            self.ids.len(),
            self.sources.len(),
            svg_count,
            decoded_raster_bytes,
            full.entries.len(),
            full.bytes,
            faded.entries.len(),
            faded.bytes
        );
    }

    /// Compose a renderable glyph id from a base icon id and an opacity in
    /// 0..1. `alpha == 1` yields the opaque bucket (the pre-warmed bitmap).
    pub fn compose(base: u16, alpha: f32) -> u16 {
        let a = alpha.clamp(0.0, 1.0);
        let bucket = (a * (ALPHA_BUCKETS as f32 - 1.0)).round() as u16;
        base.saturating_mul(ALPHA_BUCKETS)
            .saturating_add(bucket.min(ALPHA_BUCKETS - 1))
    }

    /// Stable base id for an icon name; resolves+decodes+caches on first use.
    /// Compose with an opacity (see [`IconCache::compose`]) to get a glyph id.
    pub fn id(&mut self, name: &str) -> Option<u16> {
        self.load(name, &[])
    }

    fn load(&mut self, name: &str, sizes: &[u32]) -> Option<u16> {
        if let Some(&cached) = self.ids.get(name) {
            return cached;
        }
        let mut png = Vec::new();
        let resolved = if sizes.is_empty() {
            resolve_icon(name)
        } else {
            decode_icon(name, Some(&mut png))
        }
        .map(|source| {
            let id = self.sources.len() as u16;
            self.sources.push(source);
            id
        });
        self.ids.insert(name.to_string(), resolved);
        let id = resolved?;
        // Warm one at a time, so decoded originals never accumulate at startup.
        for &size in sizes {
            let _ = self.full_bitmap(id, size, size);
        }
        if !png.is_empty() {
            self.sources[id as usize] = IconSource::Png(png.into_boxed_slice());
        }
        Some(id)
    }

    /// Reuse a base SVG and allocate only a small derived cache identity.
    pub(super) fn mode_blur_id(&mut self, base: u16, level: u8) -> Option<u16> {
        if level == 0 || level > super::mode_selector::BLUR_LEVELS {
            return None;
        }
        let key = format!("internal:mode-blur:{base}:{level}");
        if let Some(&cached) = self.ids.get(&key) {
            return cached;
        }
        self.sources.get(base as usize)?;
        if self.sources.len() >= (u16::MAX as usize + 1) / ALPHA_BUCKETS as usize {
            return None;
        }
        let id = self.sources.len() as u16;
        self.sources.push(IconSource::ModeBlur { base, level });
        self.ids.insert(key, Some(id));
        Some(id)
    }

    /// Full-alpha premultiplied bitmap for a base icon at `w`x`h` (rasterized+cached once).
    fn full_bitmap(&self, base: u16, w: u32, h: u32) -> Option<Vec<u8>> {
        let key = (base, w, h);
        if let Some(data) = self.full.borrow().get(&key) {
            return Some(data.clone());
        }
        let source = self.sources.get(base as usize)?;
        let data = match source {
            #[cfg(full_shell)]
            IconSource::Raster(img)
                if self.ids.iter().any(|(name, id)| {
                    name.starts_with("wallpaper-photo:") && *id == Some(base)
                }) =>
            {
                shell::wallpaper_fill(img, w, h)
            }
            IconSource::ModeBlur { base, level } => {
                // A 32px glyph contains the original 24px icon and a 4px
                // transparent border; premultiplied RGBA stays premultiplied.
                let iw = ((w as f32 * 0.75).round() as u32).max(1);
                let ih = ((h as f32 * 0.75).round() as u32).max(1);
                let inner = image::RgbaImage::from_raw(iw, ih, self.full_bitmap(*base, iw, ih)?)?;
                let mut padded = image::RgbaImage::new(w, h);
                let x = (w - iw) / 2;
                let y = (h - ih) / 2;
                for (ix, iy, px) in inner.enumerate_pixels() {
                    padded.put_pixel(x + ix, y + iy, *px);
                }
                let sigma = (w.min(h) as f32 / 32.0)
                    * 3.0
                    * (*level as f32 / super::mode_selector::BLUR_LEVELS as f32);
                image::imageops::blur(&padded, sigma.max(0.1)).into_raw()
            }
            #[cfg(full_shell)]
            IconSource::Svg(tree)
                if self.ids.iter().any(|(name, id)| {
                    (name.starts_with("filetype:settings-")
                        || name.starts_with("dark-ui:filetype:settings-")
                        || name.starts_with("theme-ui:"))
                        && *id == Some(base)
                }) =>
            {
                // Vector coverage is integrated at the actual requested atlas
                // size. Supersampling is a cache-miss cost, not per-frame work.
                shell::rasterize_svg_supersampled(tree, w, h)?
            }
            _ => rasterize_source(source, w, h)?,
        };
        self.full.borrow_mut().insert(key, &data, FULL_BUDGET);
        Some(data)
    }

    // Monochrome UI symbols use the mask atlas, with one independent tint
    // and no color-atlas premultiplication fringe.
    fn is_ui_symbol(&self, base: u16) -> bool {
        if let Some(IconSource::ModeBlur { base: parent, .. }) = self.sources.get(base as usize) {
            return self.is_ui_symbol(*parent);
        }
        [
            "filetype:mode-apps",
            "filetype:mode-files",
            "filetype:mode-clip",
            COPY_ICON,
        ]
        .iter()
        .any(|name| self.ids.get(*name).copied().flatten() == Some(base))
    }

    /// Rasterize (or return a cached bitmap for) the requested glyph+size. The
    /// glyph id encodes `base * ALPHA_BUCKETS + opacity_bucket`; the opaque
    /// bucket returns the full bitmap, others a cheaply scaled (premultiplied) copy.
    pub fn rasterize(&self, req: RasterizeCustomGlyphRequest) -> Option<RasterizedCustomGlyph> {
        let (w, h) = (req.width as u32, req.height as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let raw = req.id;
        let base = raw / ALPHA_BUCKETS;
        let bucket = raw % ALPHA_BUCKETS;
        // A color-atlas hit already contains the converted RGBA pixels.
        // Check before copying (or reconstructing) the original bitmap.
        let fkey = (raw, w, h);
        if let Some(data) = self.faded.borrow().get(&fkey) {
            return Some(RasterizedCustomGlyph {
                data: data.clone(),
                content_type: ContentType::Color,
            });
        }
        let full = self.full_bitmap(base, w, h)?;
        if self.is_ui_symbol(base) {
            let opacity = bucket as f32 / (ALPHA_BUCKETS - 1) as f32;
            return Some(RasterizedCustomGlyph {
                data: full
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| (p[3] as f32 * opacity).round() as u8)
                    .collect(),
                content_type: ContentType::Mask,
            });
        }
        // resvg and our resize cache use premultiplied RGBA. Glyphon's
        // color shader samples straight RGBA and uses ALPHA_BLENDING.
        // Convert once at the atlas boundary, including the opaque bucket.
        let alpha = bucket as f32 / (ALPHA_BUCKETS as f32 - 1.0);
        let data = straight_atlas_rgba(full, alpha);
        self.faded.borrow_mut().insert(fkey, &data, FADED_BUDGET);
        Some(RasterizedCustomGlyph {
            data,
            content_type: ContentType::Color,
        })
    }

    /// Avoid decoding and rasterizing every visible application at first input.
    pub fn prewarm(&mut self, names: impl IntoIterator<Item = String>) {
        for name in names {
            let _ = self.load(&name, &RESULT_ICON_SIZES);
        }
    }
}

/// Bundled file-type icons (embedded so they never depend on an installed icon
/// theme). Keyed by the suffix after `filetype:` (see `search::files`).
pub(crate) const COPY_ICON: &str = "filetype:copy";

#[cfg(full_shell)]
mod shell;

const FILETYPE_ICONS: &[(&str, &[u8])] = &[
    (
        "document",
        include_bytes!("../../assets/icons/filetypes/document.svg"),
    ),
    (
        "image",
        include_bytes!("../../assets/icons/filetypes/image.svg"),
    ),
    (
        "video",
        include_bytes!("../../assets/icons/filetypes/video.svg"),
    ),
    (
        "audio",
        include_bytes!("../../assets/icons/filetypes/audio.svg"),
    ),
    (
        "archive",
        include_bytes!("../../assets/icons/filetypes/archive.svg"),
    ),
    (
        "code",
        include_bytes!("../../assets/icons/filetypes/code.svg"),
    ),
    (
        "calc",
        include_bytes!("../../assets/icons/filetypes/calc.svg"),
    ),
    (
        "clip",
        include_bytes!("../../assets/icons/filetypes/clip.svg"),
    ),
    (
        "command",
        include_bytes!("../../assets/icons/filetypes/command.svg"),
    ),
    (
        "mode-all",
        include_bytes!("../../assets/icons/modes/all.svg"),
    ),
    (
        "mode-apps",
        include_bytes!("../../assets/icons/modes/apps.svg"),
    ),
    (
        "mode-files",
        include_bytes!("../../assets/icons/modes/files.svg"),
    ),
    (
        "mode-clip",
        include_bytes!("../../assets/icons/modes/clip.svg"),
    ),
    ("copy", include_bytes!("../../assets/icons/modes/clip.svg")),
];

/// Resolve an icon name (or absolute path) from the `.desktop` `Icon=` key to a
/// decoded source. Returns `None` if it can't be found or decoded.
fn resolve_icon(name: &str) -> Option<IconSource> {
    decode_icon(name, None)
}

/// During launcher prewarm, keep the smaller PNG for future scale changes.
fn decode_icon(name: &str, backup: Option<&mut Vec<u8>>) -> Option<IconSource> {
    #[cfg(full_shell)]
    let (name, phase, dark) = shell::parse_name(name)?;
    #[cfg(full_shell)]
    if name.starts_with("wallpaper-photo:") || name.starts_with("mixer-app:") {
        return shell::custom_source(name, dark);
    }
    // Bundled file-type icon: "filetype:<key>".
    if let Some(key) = name.strip_prefix("filetype:") {
        let icons = FILETYPE_ICONS.iter();
        #[cfg(full_shell)]
        let icons = icons.chain(shell::SETTINGS_ICONS);
        let bytes = icons
            .copied()
            .find_map(|(k, bytes)| (k == key).then_some(bytes))?;
        #[cfg(full_shell)]
        let themed = shell::tint_svg(bytes, phase);
        #[cfg(full_shell)]
        let bytes = themed.as_deref().map_or(bytes, str::as_bytes);
        let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()).ok()?;
        return Some(IconSource::Svg(Box::new(tree)));
    }

    let path: PathBuf = if Path::new(name).is_absolute() {
        PathBuf::from(name)
    } else {
        freedesktop_icons::lookup(name)
            .with_size(64)
            .with_cache()
            .find()?
    };

    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match (ext.as_str(), backup) {
        ("svg" | "svgz", _) => {
            let data = std::fs::read(&path).ok()?;
            let tree =
                resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
            Some(IconSource::Svg(Box::new(tree)))
        }
        ("png", Some(backup)) if path.metadata().ok()?.len() <= 4 * 1024 * 1024 => {
            let bytes = std::fs::read(path).ok()?;
            let img = decode_png(&bytes)?;
            // Keep small icons decoded. A scale change should only cost an
            // extra decode when retaining the PNG saves substantial space.
            if img.as_raw().len() >= 64 * 64 * 4 && bytes.len() < img.as_raw().len() / 2 {
                *backup = bytes;
            }
            Some(IconSource::Raster(img))
        }
        _ => Some(IconSource::Raster(image::open(path).ok()?.into_rgba8())),
    }
}

/// Convert the premultiplied filtering representation to straight RGBA
/// required by Glyphon's standard source-alpha blend. Fade affects alpha only.
fn straight_atlas_rgba(mut data: Vec<u8>, opacity: f32) -> Vec<u8> {
    for px in data.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a == 0 {
            px.fill(0);
            continue;
        }
        for c in &mut px[..3] {
            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
        px[3] = (a as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
    }
    data
}

#[cfg(test)]
mod atlas_color_tests {
    use super::*;
    #[test]
    fn no_double_alpha_at_color_edges() {
        assert_eq!(
            straight_atlas_rgba(vec![128, 64, 0, 128], 1.0),
            vec![255, 128, 0, 128]
        );
        assert_eq!(
            straight_atlas_rgba(vec![128, 64, 0, 128], 0.5),
            vec![255, 128, 0, 64]
        );
        assert_eq!(straight_atlas_rgba(vec![0, 0, 0, 0], 1.0), vec![0, 0, 0, 0]);
        assert_eq!(
            straight_atlas_rgba(vec![23, 100, 240, 255], 1.0),
            vec![23, 100, 240, 255]
        );
    }
}

fn decode_png(data: &[u8]) -> Option<image::RgbaImage> {
    Some(
        image::load_from_memory_with_format(data, image::ImageFormat::Png)
            .ok()?
            .into_rgba8(),
    )
}

fn rasterize_source(source: &IconSource, w: u32, h: u32) -> Option<Vec<u8>> {
    let data = match source {
        IconSource::Svg(tree) => {
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
            let size = tree.size();
            let scale = (w as f32 / size.width()).min(h as f32 / size.height());
            let tx = (w as f32 - size.width() * scale) * 0.5;
            let ty = (h as f32 - size.height() * scale) * 0.5;
            let transform =
                resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
            resvg::render(tree, transform, &mut pixmap.as_mut());
            pixmap.data().to_vec()
        }
        IconSource::ModeBlur { .. } => return None, // resolved through IconCache
        IconSource::Raster(img) => rasterize_rgba(img.clone(), w, h),
        IconSource::Png(data) => rasterize_rgba(decode_png(data)?, w, h),
    };
    Some(data)
}

// Filter in premultiplied space to preserve transparent edges.
fn rasterize_rgba(mut source: image::RgbaImage, w: u32, h: u32) -> Vec<u8> {
    for px in source.pixels_mut() {
        let a = px.0[3] as u16;
        for c in &mut px.0[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    let scale =
        (w as f32 / source.width().max(1) as f32).min(h as f32 / source.height().max(1) as f32);
    let iw = ((source.width() as f32 * scale).round() as u32).clamp(1, w);
    let ih = ((source.height() as f32 * scale).round() as u32).clamp(1, h);
    let resized = image::imageops::resize(&source, iw, ih, image::imageops::FilterType::Lanczos3);
    let mut padded = image::RgbaImage::new(w, h);
    image::imageops::replace(
        &mut padded,
        &resized,
        ((w - iw) / 2) as i64,
        ((h - ih) / 2) as i64,
    );
    let mut data = padded.into_raw();
    // Lanczos may overshoot at high contrast edges. Keep RGB<=A.
    for px in data.as_chunks_mut::<4>().0 {
        let a = px[3];
        for c in &mut px[..3] {
            *c = (*c).min(a);
        }
    }
    data
}

#[cfg(test)]
mod bitmap_budget_tests {
    use super::*;
    #[test]
    fn bundled_icons_render_without_svg_fonts() {
        let icons = FILETYPE_ICONS.iter();
        #[cfg(full_shell)]
        let icons = icons.chain(shell::SETTINGS_ICONS);
        for &(key, _) in icons {
            let name = format!("filetype:{key}");
            let source = resolve_icon(&name).unwrap_or_else(|| panic!("missing {name}"));
            let pixels = rasterize_source(&source, 32, 32).unwrap();
            assert!(
                pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
                "empty {name}"
            );
        }
    }

    #[test]
    fn large_png_survives_eviction_and_rescaling_without_the_source_file() {
        let path = std::env::temp_dir().join(format!("hks-icon-{}.png", std::process::id()));
        let pixels =
            image::RgbaImage::from_fn(160, 128, |x, y| image::Rgba([245, y as u8, 100, x as u8]));
        let mut file = std::fs::File::create_new(&path).unwrap();
        pixels.write_to(&mut file, image::ImageFormat::Png).unwrap();
        drop(file);
        let mut cache = IconCache::default();
        let name = path.to_str().unwrap();
        cache.prewarm([name.to_owned(), name.to_owned()]);
        std::fs::remove_file(path.as_path()).unwrap();
        let id = cache.id(name).unwrap();
        assert!(matches!(cache.sources.as_slice(), [IconSource::Png(_)]));
        assert_eq!(cache.full.borrow().bytes, 32 * 32 * 4);
        *cache.full.borrow_mut() = BitmapCache::default();
        for size in [27, 32, 41, 54] {
            assert_eq!(
                cache.full_bitmap(id, size, size).unwrap(),
                rasterize_rgba(pixels.clone(), size, size)
            );
        }
    }

    #[test]
    fn atlas_hit_survives_full_cache_eviction() {
        let mut cache = IconCache::default();
        let id = cache.id("filetype:document").unwrap();
        let req = RasterizeCustomGlyphRequest {
            id: IconCache::compose(id, 0.6),
            width: 32,
            height: 32,
            x_bin: glyphon::cosmic_text::SubpixelBin::Zero,
            y_bin: glyphon::cosmic_text::SubpixelBin::Zero,
            scale: 1.2,
        };
        let data = cache.rasterize(req).unwrap().data;
        *cache.full.borrow_mut() = BitmapCache::default();
        assert_eq!(cache.rasterize(req).unwrap().data, data);
        assert!(cache.full.borrow().entries.is_empty());
    }

    #[test]
    fn budget_and_replacement() {
        let mut c = BitmapCache::default();
        c.insert((1, 1, 1), &[0; 4], 8);
        c.insert((1, 1, 1), &[0; 3], 8);
        assert_eq!(c.bytes, 3);
        c.insert((2, 1, 1), &[0; 6], 8);
        assert_eq!(c.bytes, 6);
        assert_eq!(c.entries.len(), 1);
        c.insert((3, 1, 1), &[0; 9], 8);
        assert_eq!(c.bytes, 6);
    }
}

#[cfg(test)]
mod mode_blur_tests {
    use super::*;
    #[test]
    fn ui_symbols_and_blur_variants_are_masks() {
        let mut c = IconCache::default();
        for name in [
            "filetype:mode-apps",
            "filetype:mode-files",
            "filetype:mode-clip",
            COPY_ICON,
        ] {
            let id = c.id(name).unwrap();
            assert!(c.is_ui_symbol(id));
            let blur = c.mode_blur_id(id, 3).unwrap();
            assert!(c.is_ui_symbol(blur));
        }
        let other = c.id("filetype:document").unwrap();
        assert!(!c.is_ui_symbol(other));
    }
    #[test]
    fn blur_variant_is_cached_and_softens_alpha() {
        let mut c = IconCache::default();
        let base = c.id("filetype:mode-apps").unwrap();
        let blur = c
            .mode_blur_id(base, super::super::mode_selector::BLUR_LEVELS)
            .unwrap();
        assert_eq!(
            Some(blur),
            c.mode_blur_id(base, super::super::mode_selector::BLUR_LEVELS)
        );
        let sharp = c.full_bitmap(base, 24, 24).unwrap();
        let soft = c.full_bitmap(blur, 32, 32).unwrap();
        assert_eq!(soft.len(), 32 * 32 * 4);
        assert!(
            soft.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap()
                < sharp.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap()
        );
        assert_eq!(soft, c.full_bitmap(blur, 32, 32).unwrap());
    }
}

/// Fixed, supersampled mask layers for detached mode symbols. All blur levels
/// have identical padding and center, including level zero. Built only once
/// per GPU renderer and independent of output scale.
pub(super) fn mode_symbol_masks(name: &str, size: u32, levels: u32) -> Vec<Vec<u8>> {
    let mut padded = image::RgbaImage::new(size, size);
    let inner = size * 3 / 4;
    if let Some(data) = resolve_icon(name).and_then(|s| rasterize_source(&s, inner, inner))
        && let Some(img) = image::RgbaImage::from_raw(inner, inner, data)
    {
        let offset = ((size - inner) / 2) as i64;
        image::imageops::replace(&mut padded, &img, offset, offset);
    }
    (0..=levels)
        .map(|i| {
            let img = if i == 0 {
                padded.clone()
            } else {
                image::imageops::blur(
                    &padded,
                    (size as f32 / 32.0) * 3.0 * i as f32 / levels.max(1) as f32,
                )
            };
            img.pixels().map(|px| px.0[3]).collect()
        })
        .collect()
}
