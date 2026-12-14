//! Full Shell assets, mixer icon lookup and wallpaper previews.
use super::{IconSource, resolve_icon};
use std::collections::HashMap;

pub(super) const SETTINGS_ICONS: &[(&str, &[u8])] = &[
    (
        "settings-general",
        include_bytes!("../../../assets/icons/settings/general.svg"),
    ),
    (
        "settings-app",
        include_bytes!("../../../assets/icons/settings/app.svg"),
    ),
    (
        "settings-search",
        include_bytes!("../../../assets/icons/settings/search.svg"),
    ),
    (
        "settings-clear",
        include_bytes!("../../../assets/icons/settings/clear.svg"),
    ),
    (
        "settings-account",
        include_bytes!("../../../assets/icons/settings/account.svg"),
    ),
    (
        "settings-nav-back",
        include_bytes!("../../../assets/icons/settings/nav-back.svg"),
    ),
    (
        "settings-nav-forward",
        include_bytes!("../../../assets/icons/settings/nav-forward.svg"),
    ),
    (
        "settings-dropdown",
        include_bytes!("../../../assets/icons/settings/dropdown.svg"),
    ),
    (
        "settings-checkmark",
        include_bytes!("../../../assets/icons/settings/checkmark.svg"),
    ),
    (
        "settings-popup-arrows",
        include_bytes!("../../../assets/icons/settings/popup-arrows.svg"),
    ),
    (
        "settings-audio-mic",
        include_bytes!("../../../assets/icons/settings/audio-mic.svg"),
    ),
    (
        "settings-audio-speaker",
        include_bytes!("../../../assets/icons/settings/audio-speaker.svg"),
    ),
    (
        "settings-audio-muted",
        include_bytes!("../../../assets/icons/settings/audio-muted.svg"),
    ),
    (
        "settings-audio-mixed",
        include_bytes!("../../../assets/icons/settings/audio-mixed.svg"),
    ),
    (
        "settings-audio-headphones",
        include_bytes!("../../../assets/icons/settings/audio-headphones.svg"),
    ),
    (
        "settings-audio-display",
        include_bytes!("../../../assets/icons/settings/audio-display.svg"),
    ),
    (
        "settings-wifi",
        include_bytes!("../../../assets/icons/settings/wifi.svg"),
    ),
    (
        "settings-bluetooth",
        include_bytes!("../../../assets/icons/settings/bluetooth.svg"),
    ),
    (
        "settings-network",
        include_bytes!("../../../assets/icons/settings/network.svg"),
    ),
    (
        "settings-battery",
        include_bytes!("../../../assets/icons/settings/battery.svg"),
    ),
    (
        "settings-accessibility",
        include_bytes!("../../../assets/icons/settings/accessibility.svg"),
    ),
    (
        "settings-desktop-dock",
        include_bytes!("../../../assets/icons/settings/desktop-dock.svg"),
    ),
    (
        "settings-displays",
        include_bytes!("../../../assets/icons/settings/displays.svg"),
    ),
    (
        "settings-menu-bar",
        include_bytes!("../../../assets/icons/settings/menu-bar.svg"),
    ),
    (
        "settings-wallpaper",
        include_bytes!("../../../assets/icons/settings/wallpaper.svg"),
    ),
    (
        "settings-notifications",
        include_bytes!("../../../assets/icons/settings/notifications.svg"),
    ),
    (
        "settings-sound",
        include_bytes!("../../../assets/icons/settings/sound.svg"),
    ),
    (
        "settings-focus",
        include_bytes!("../../../assets/icons/settings/focus.svg"),
    ),
    (
        "settings-launcher",
        include_bytes!("../../../assets/icons/settings/launcher.svg"),
    ),
    (
        "settings-appearance",
        include_bytes!("../../../assets/icons/settings/appearance.svg"),
    ),
    (
        "settings-language",
        include_bytes!("../../../assets/icons/settings/language.svg"),
    ),
    (
        "settings-about",
        include_bytes!("../../../assets/icons/settings/about.svg"),
    ),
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

pub(super) fn parse_name(name: &str) -> Option<(&str, f32, bool)> {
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
    Some((name, phase, dark))
}

pub(super) fn custom_source(name: &str, dark: bool) -> Option<IconSource> {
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
    None
}

pub(super) fn tint_svg(bytes: &[u8], phase: f32) -> Option<String> {
    if phase == 0.0 {
        return None;
    }
    let mut svg = String::from_utf8_lossy(bytes).into_owned();
    for (from, a, b) in [
        ("#424247", [66, 66, 71], [200, 200, 208]),
        ("#515158", [81, 81, 88], [196, 196, 206]),
        ("#77777c", [119, 119, 124], [168, 168, 178]),
        ("#85858a", [133, 133, 138], [139, 139, 152]),
        ("#005cbe", [0, 92, 190], [111, 169, 255]),
    ] {
        let c = crate::renderer::theme::mix_label(
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            phase,
        );
        svg = svg.replace(from, &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    }

    Some(svg)
}

/// Render tiny settings icons at 4x, then average pixel coverage in
/// premultiplied RGBA. No sharpening halo and no straight-alpha fringe.
/// Large requests are capped to the normal direct SVG path.
pub(super) fn rasterize_svg_supersampled(
    tree: &resvg::usvg::Tree,
    w: u32,
    h: u32,
) -> Option<Vec<u8>> {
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
    use super::super::IconCache;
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
pub(super) fn wallpaper_fill(img: &image::RgbaImage, w: u32, h: u32) -> Vec<u8> {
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
