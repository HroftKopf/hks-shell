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
// The variants differ a lot in size (a parsed SVG tree vs an RGBA bitmap), but
// there are only a handful of cached sources, so the enum is not boxed.
#[allow(clippy::large_enum_variant)]
pub enum IconSource {
    Svg(resvg::usvg::Tree),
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
        if self.sources.get(base as usize).is_none() {
            return None;
        }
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
            IconSource::Raster(img)
                if self.ids.iter().any(|(name, id)| {
                    name.starts_with("wallpaper-photo:") && *id == Some(base)
                }) =>
            {
                wallpaper_fill(img, w, h)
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
                rasterize_svg_supersampled(tree, w, h)?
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
                    .chunks_exact(4)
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

const FILETYPE_ICONS: &[(&str, &[u8])] = &[
    (
        "settings-general",
        include_bytes!("../../assets/icons/settings/general.svg"),
    ),
    (
        "settings-app",
        include_bytes!("../../assets/icons/settings/app.svg"),
    ),
    (
        "settings-search",
        include_bytes!("../../assets/icons/settings/search.svg"),
    ),
    (
        "settings-clear",
        include_bytes!("../../assets/icons/settings/clear.svg"),
    ),
    (
        "settings-account",
        include_bytes!("../../assets/icons/settings/account.svg"),
    ),
    (
        "settings-nav-back",
        include_bytes!("../../assets/icons/settings/nav-back.svg"),
    ),
    (
        "settings-nav-forward",
        include_bytes!("../../assets/icons/settings/nav-forward.svg"),
    ),
    (
        "settings-dropdown",
        include_bytes!("../../assets/icons/settings/dropdown.svg"),
    ),
    (
        "settings-checkmark",
        include_bytes!("../../assets/icons/settings/checkmark.svg"),
    ),
    (
        "settings-popup-arrows",
        include_bytes!("../../assets/icons/settings/popup-arrows.svg"),
    ),
    (
        "settings-audio-mic",
        include_bytes!("../../assets/icons/settings/audio-mic.svg"),
    ),
    (
        "settings-audio-speaker",
        include_bytes!("../../assets/icons/settings/audio-speaker.svg"),
    ),
    (
        "settings-audio-muted",
        include_bytes!("../../assets/icons/settings/audio-muted.svg"),
    ),
    (
        "settings-audio-mixed",
        include_bytes!("../../assets/icons/settings/audio-mixed.svg"),
    ),
    (
        "settings-audio-headphones",
        include_bytes!("../../assets/icons/settings/audio-headphones.svg"),
    ),
    (
        "settings-audio-display",
        include_bytes!("../../assets/icons/settings/audio-display.svg"),
    ),
    (
        "settings-wifi",
        include_bytes!("../../assets/icons/settings/wifi.svg"),
    ),
    (
        "settings-bluetooth",
        include_bytes!("../../assets/icons/settings/bluetooth.svg"),
    ),
    (
        "settings-network",
        include_bytes!("../../assets/icons/settings/network.svg"),
    ),
    (
        "settings-battery",
        include_bytes!("../../assets/icons/settings/battery.svg"),
    ),
    (
        "settings-accessibility",
        include_bytes!("../../assets/icons/settings/accessibility.svg"),
    ),
    (
        "settings-desktop-dock",
        include_bytes!("../../assets/icons/settings/desktop-dock.svg"),
    ),
    (
        "settings-displays",
        include_bytes!("../../assets/icons/settings/displays.svg"),
    ),
    (
        "settings-menu-bar",
        include_bytes!("../../assets/icons/settings/menu-bar.svg"),
    ),
    (
        "settings-wallpaper",
        include_bytes!("../../assets/icons/settings/wallpaper.svg"),
    ),
    (
        "settings-notifications",
        include_bytes!("../../assets/icons/settings/notifications.svg"),
    ),
    (
        "settings-sound",
        include_bytes!("../../assets/icons/settings/sound.svg"),
    ),
    (
        "settings-focus",
        include_bytes!("../../assets/icons/settings/focus.svg"),
    ),
    (
        "settings-launcher",
        include_bytes!("../../assets/icons/settings/launcher.svg"),
    ),
    (
        "settings-appearance",
        include_bytes!("../../assets/icons/settings/appearance.svg"),
    ),
    (
        "settings-language",
        include_bytes!("../../assets/icons/settings/language.svg"),
    ),
    (
        "settings-about",
        include_bytes!("../../assets/icons/settings/about.svg"),
    ),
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

// Index installed desktop entries only once, on the first mixer icon lookup.
// Match exact names/IDs rather than guessing from unrelated process names.
fn mixer_icon_key(s: &str) -> String {
    s.trim().trim_end_matches(".desktop").to_ascii_lowercase()
}
fn mixer_desktop_icons() -> &'static HashMap<String, Vec<String>> {
    use freedesktop_desktop_entry::{DesktopEntry, Iter, default_paths, get_languages_from_env};
    static INDEX: std::sync::OnceLock<HashMap<String, Vec<String>>> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let locales = get_languages_from_env();
        let mut index: HashMap<String, Vec<String>> = HashMap::new();
        for path in Iter::new(default_paths()) {
            let Ok(entry) = DesktopEntry::from_path(path, Some(locales.as_slice())) else {
                continue;
            };
            if entry.hidden() || entry.type_() != Some("Application") {
                continue;
            }
            let Some(icon) = entry.icon() else {
                continue;
            };
            let mut keys = vec![mixer_icon_key(entry.appid.as_str())];
            if let Some(name) = entry.name(&locales) {
                keys.push(mixer_icon_key(name.as_ref()));
            }
            for key in keys {
                let values = index.entry(key).or_default();
                if !values.iter().any(|v| v == icon) {
                    values.push(icon.to_owned());
                }
            }
        }
        index
    })
}
fn mixer_icon_aliases(app: &str) -> &'static [&'static str] {
    match mixer_icon_key(app).as_str() {
        "discord" | "discordcanary" | "discordptb" | "com.discordapp.discord" => &[
            "discord",
            "com.discordapp.Discord",
            "Discord",
            "discord-canary",
            "discord-ptb",
        ],
        "zen" | "zen-bin" | "zen-browser" | "zen browser" | "app.zen_browser.zen" => {
            &["app.zen_browser.zen", "zen-browser", "zen"]
        }
        "dota2" | "dota 2" => &["steam_icon_570", "dota2"],
        _ => &[],
    }
}
/// Resolve an icon name (or absolute path) from the `.desktop` `Icon=` key to a
/// decoded source. Returns `None` if it can't be found or decoded.
fn resolve_icon(name: &str) -> Option<IconSource> {
    decode_icon(name, None)
}

/// During launcher prewarm, keep the smaller PNG for future scale changes.
fn decode_icon(name: &str, backup: Option<&mut Vec<u8>>) -> Option<IconSource> {
    let dark = name.starts_with("dark-ui:");
    let name = name.strip_prefix("dark-ui:").unwrap_or(name);
    let (phase, name) = if let Some((step, base)) = name
        .strip_prefix("theme-ui:")
        .and_then(|v| v.split_once(':'))
    {
        (step.parse::<u8>().ok()?.min(16) as f32 / 16.0, base)
    } else {
        (if dark { 1.0 } else { 0.0 }, name)
    };
    if let Some(path) = name.strip_prefix("wallpaper-photo:") {
        return Some(IconSource::Raster(image::open(path).ok()?.to_rgba8()));
    }
    if let Some(app) = name.strip_prefix("mixer-app:") {
        let (hint, title) = app.split_once('\n').unwrap_or((app, app));
        let hint = hint.trim_end_matches(".desktop");
        let title = title.trim_end_matches(".desktop");
        let mut candidates = vec![hint, title];
        candidates.extend_from_slice(mixer_icon_aliases(hint));
        candidates.extend_from_slice(mixer_icon_aliases(title));
        // Prefer a real application icon from its desktop entry. Generic
        // audio metadata is not evidence that the app has a speaker icon.
        let index = mixer_desktop_icons();
        for candidate in &candidates {
            if let Some(names) = index.get(&mixer_icon_key(candidate)) {
                for icon in names {
                    if !icon.starts_with("mixer-app:") {
                        if let Some(source) = resolve_icon(icon) {
                            return Some(source);
                        }
                    }
                }
            }
        }
        for candidate in candidates {
            let key = mixer_icon_key(candidate);
            if candidate.is_empty()
                || candidate.starts_with("mixer-app:")
                || key.starts_with("audio-")
                || key == "multimedia-player"
            {
                continue;
            }
            if let Some(icon) = resolve_icon(candidate) {
                return Some(icon);
            }
        }
        return resolve_icon(if dark {
            "dark-ui:filetype:settings-audio-speaker"
        } else {
            "filetype:settings-audio-speaker"
        });
    }
    // Bundled file-type icon: "filetype:<key>".
    if let Some(key) = name.strip_prefix("filetype:") {
        let bytes = FILETYPE_ICONS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, b)| *b)?;
        let themed;
        let bytes = if phase > 0.0 {
            let mut svg = String::from_utf8_lossy(bytes).into_owned();
            for (from, a, b) in [
                ("#424247", [66, 66, 71], [200, 200, 208]),
                ("#515158", [81, 81, 88], [196, 196, 206]),
                ("#77777c", [119, 119, 124], [168, 168, 178]),
                ("#85858a", [133, 133, 138], [139, 139, 152]),
                ("#005cbe", [0, 92, 190], [111, 169, 255]),
            ] {
                let c = super::theme::mix_label(
                    [a[0], a[1], a[2], 255],
                    [b[0], b[1], b[2], 255],
                    phase,
                );
                svg = svg.replace(from, &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
            }
            themed = svg;
            themed.as_bytes()
        } else {
            bytes
        };
        let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()).ok()?;
        return Some(IconSource::Svg(tree));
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
            Some(IconSource::Svg(tree))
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
    for px in data.chunks_exact_mut(4) {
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

/// Render tiny settings icons at 4x, then average pixel coverage in
/// premultiplied RGBA. No sharpening halo and no straight-alpha fringe.
/// Large requests are capped to the normal direct SVG path.
fn rasterize_svg_supersampled(tree: &resvg::usvg::Tree, w: u32, h: u32) -> Option<Vec<u8>> {
    if w == 0 || h == 0 {
        return None;
    }
    let samples = if w.max(h) <= 128 { 4 } else { 1 };
    let sw = w.checked_mul(samples)?;
    let sh = h.checked_mul(samples)?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(sw, sh)?;
    let size = tree.size();
    let scale = (sw as f32 / size.width()).min(sh as f32 / size.height());
    let tx = (sw as f32 - size.width() * scale) * 0.5;
    let ty = (sh as f32 - size.height() * scale) * 0.5;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    if samples == 1 {
        return Some(pixmap.data().to_vec());
    }
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let divisor = samples * samples;
    let data = pixmap.data();
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..samples {
                for dx in 0..samples {
                    let i = (((y * samples + dy) * sw + x * samples + dx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u32::from(data[i + c]);
                    }
                }
            }
            let i = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                out[i + c] = ((sum[c] + divisor / 2) / divisor) as u8;
            }
        }
    }
    Some(out)
}
#[cfg(test)]
mod settings_icon_quality_tests {
    use super::*;
    #[test]
    fn supersampled_icons_preserve_coverage_and_premultiplication() {
        let mut cache = IconCache::default();
        for name in [
            "filetype:settings-wifi",
            "filetype:settings-general",
            "filetype:settings-sound",
        ] {
            let base = cache.id(name).unwrap();
            for size in [25, 28, 30, 34, 40, 52] {
                let data = cache.full_bitmap(base, size, size).unwrap();
                assert_eq!(data.len(), (size * size * 4) as usize);
                assert!(
                    data.chunks_exact(4)
                        .all(|p| p[..3].iter().all(|c| *c <= p[3]))
                );
                assert!(data.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
                assert!(data.chunks_exact(4).any(|p| p[3] == 255));
                assert_eq!(cache.full_bitmap(base, size, size).unwrap(), data);
            }
        }
    }
}

/// Rasterize one decoded source at `w`x`h` into premultiplied RGBA for
/// filtering and caching. Conversion to straight RGBA happens at upload.
fn wallpaper_fill(img: &image::RgbaImage, w: u32, h: u32) -> Vec<u8> {
    let mut source = img.clone();
    for p in source.pixels_mut() {
        let a = p.0[3] as u16;
        for c in &mut p.0[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    let mut out = image::DynamicImage::ImageRgba8(source)
        .resize_to_fill(w, h, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
        .into_raw();
    for p in out.chunks_exact_mut(4) {
        let a = p[3];
        for c in &mut p[..3] {
            *c = (*c).min(a);
        }
    }
    out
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
    for px in data.chunks_exact_mut(4) {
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
            soft.chunks_exact(4).map(|p| p[3]).max().unwrap()
                < sharp.chunks_exact(4).map(|p| p[3]).max().unwrap()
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
    if let Some(data) = resolve_icon(name).and_then(|s| rasterize_source(&s, inner, inner)) {
        if let Some(img) = image::RgbaImage::from_raw(inner, inner, data) {
            let offset = ((size - inner) / 2) as i64;
            image::imageops::replace(&mut padded, &img, offset, offset);
        }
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

#[cfg(test)]
mod mixer_icon_identity_tests {
    use super::*;
    #[test]
    fn discord_and_zen_aliases_cover_desktop_ids() {
        assert_eq!(
            mixer_icon_key("com.discordapp.Discord.desktop"),
            "com.discordapp.discord"
        );
        assert!(mixer_icon_aliases("Discord").contains(&"com.discordapp.Discord"));
        assert!(mixer_icon_aliases("Zen Browser").contains(&"app.zen_browser.zen"));
        assert!(mixer_icon_aliases("Unrelated App").is_empty());
    }
}

#[cfg(test)]
mod wallpaper_fill_tests {
    use super::*;
    #[test]
    fn full_frame_no_letterbox() {
        let img = image::RgbaImage::from_pixel(100, 100, image::Rgba([30, 50, 80, 255]));
        for (w, h) in [(344, 144), (192, 108), (108, 192)] {
            let b = wallpaper_fill(&img, w, h);
            assert_eq!(b.len(), (w * h * 4) as usize);
            assert!(b.chunks_exact(4).all(|p| p == [30, 50, 80, 255]));
        }
    }
}
