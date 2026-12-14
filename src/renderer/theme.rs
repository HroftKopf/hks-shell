//! Built-in appearance presets. Geometry and animation do not belong here.
//! Additional light/dark palettes can be added here.
use super::GlassParams;
use glyphon::Color;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    #[serde(alias = "macos-style")]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub foreground: [u8; 3],
    pub secondary: [u8; 3],
    pub symbol: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    pub icon_tile: [u8; 3],
    pub icon_tile_shadow: f32,
}
impl Palette {
    pub const LIGHT: Self = Self {
        foreground: [24, 33, 40],
        secondary: [56, 68, 78],
        symbol: [55, 67, 76],
        accent: [57, 111, 200],
        on_accent: [255, 255, 255],
        icon_tile: [255, 255, 255],
        icon_tile_shadow: 0.07,
    };
    pub const DARK: Self = Self {
        foreground: [245, 245, 248],
        secondary: [205, 208, 216],
        symbol: [222, 225, 232],
        accent: [44, 111, 225],
        on_accent: [255, 255, 255],
        icon_tile: [58, 59, 65],
        icon_tile_shadow: 0.15,
    };
    // The inline completion/action plate has a light fill in both themes.
    // Its labels must follow the plate's background, not the launcher tint.
    pub fn inline_plate_color(primary: bool) -> Color {
        Self::color(
            if primary {
                Self::LIGHT.foreground
            } else {
                Self::LIGHT.secondary
            },
            if primary { 255 } else { 230 },
        )
    }
    pub fn color(rgb: [u8; 3], alpha: u8) -> Color {
        Color::rgba(rgb[0], rgb[1], rgb[2], alpha)
    }
    pub fn uniforms(self) -> [[f32; 4]; 5] {
        let pack = |v: [u8; 3], a: f32| {
            [
                v[0] as f32 / 255.0,
                v[1] as f32 / 255.0,
                v[2] as f32 / 255.0,
                a,
            ]
        };
        [
            pack(self.foreground, 1.0),
            pack(self.secondary, 1.0),
            pack(self.symbol, 1.0),
            pack(self.accent, 1.0),
            pack(self.icon_tile, self.icon_tile_shadow),
        ]
    }
}
impl Theme {
    pub fn is_dark(self) -> bool {
        self == Self::Dark
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
    pub fn apply(self, mut p: GlassParams) -> GlassParams {
        match self {
            Self::Light => {
                p.palette = Palette::LIGHT;
                p.tint_rgb = [236.0 / 255.0, 236.0 / 255.0, 239.0 / 255.0];
                p.base_alpha = 0.82;
                p.edge_alpha_scale = 1.0;
                p.highlight_strength = 0.0;
                p.outline_width = 0.8;
                p.outline_opacity = 0.52;
                p.outline_rgb = [100.0 / 255.0; 3];
                p.shadow_opacity = 0.23;
                p.shadow_softness = 9.0;
                p.shadow_offset_y = 4.0;
            }
            Self::Dark => {
                p.palette = Palette::DARK;
                p.tint_rgb = [0.085, 0.085, 0.105];
                p.base_alpha = 0.82;
                p.edge_alpha_scale = 1.0;
                p.highlight_strength = 0.0;
                p.outline_width = 0.8;
                p.outline_opacity = 0.36;
                p.outline_rgb = [0.84, 0.84, 0.88];
                p.shadow_opacity = 0.26;
                p.shadow_softness = 9.0;
                p.shadow_offset_y = 4.0;
            }
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn light_material_is_soft_gray() {
        let p = Theme::Light.apply(GlassParams::default());
        assert_eq!(p.tint_rgb, [236.0 / 255.0, 236.0 / 255.0, 239.0 / 255.0]);
        assert_eq!(p.base_alpha, 0.82);
        assert_eq!(p.outline_rgb[0], p.outline_rgb[2]);
    }
}

// The settings scene uses a shared light design palette as its semantic
// baseline. Neutral surface tokens are mapped to dark elevations, while
// accent colors, image contents, shadows and control thumbs are preserved.
// This happens before composition, never on a rendered framebuffer.
pub const CONTROL_THUMB: [f32; 4] = [0.99, 0.99, 0.99, 1.0];
// Swap the former Settings window and sidebar elevations exactly.
const DARK_WINDOW: [f32; 3] = [0.15, 0.15, 0.17];
const DARK_SIDEBAR: [f32; 3] = [0.115, 0.115, 0.13];
const DARK_GROUP: [f32; 3] = [0.165, 0.165, 0.185];
pub fn mix_rgba(a: [f32; 4], b: [f32; 4], phase: f32) -> [f32; 4] {
    let p = phase.clamp(0.0, 1.0);
    if p == 0.0 {
        return a;
    }
    if p == 1.0 {
        return b;
    }
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * p)
}
pub fn mix_label(a: [u8; 4], b: [u8; 4], phase: f32) -> [u8; 4] {
    let p = phase.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * p).round() as u8)
}
/// Transform only semantic colors, not the geometry, texture or subtree opacity.
/// A fresh light scene is built for each frame, so interpolation never accumulates.
pub fn settings_scene_palette(node: &mut super::hierarchy::LayerNode, phase: f32) {
    let phase = phase.clamp(0.0, 1.0);
    if phase == 0.0 {
        return;
    }
    if let Some(p) = node.panel.as_mut() {
        let dark = if p.glass > 0.6 {
            // Liquid is an optical lens, not an elevated grey fill. Match
            // the neutral dark backing; the shader adapts the rim to the scene.
            [0.17, 0.17, 0.19, p.fill[3]]
        } else if p.glass > 0.0 {
            // Preserve the established Frosted tint.
            [0.29, 0.29, 0.32, p.fill[3]]
        } else {
            dark_fill(p.fill, p.shadow_softness > 0.0)
        };
        p.fill = mix_rgba(p.fill, dark, phase);
        let mut outline = p.outline;
        if outline[3] > 0.0 {
            if outline[..3] == [0.0; 3] {
                outline[..3].copy_from_slice(&[0.86, 0.86, 0.90]);
                outline[3] *= 0.65;
            } else if outline == [1.0; 4] && p.radius > 0.0 {
                outline = [0.26, 0.26, 0.29, 1.0];
            }
        }
        p.outline = mix_rgba(p.outline, outline, phase);
    }
    if let Some(l) = node.label.as_mut() {
        let rgb = [l.color[0], l.color[1], l.color[2]];
        let out = match rgb {
            [31, 31, 34] => [235, 235, 239],
            [100, 100, 105] => [170, 170, 180],
            [150, 150, 155] => [125, 125, 137],
            [0, 92, 190] => [111, 169, 255],
            _ => rgb,
        };
        l.color = mix_label(l.color, [out[0], out[1], out[2], l.color[3]], phase);
    }
    if let Some(icon) = node.icon.as_mut() {
        // Bounded 16-step SVG palette cache for monochrome UI symbols.
        // Installed application icons stay unchanged; their generic fallback
        // changes at the midpoint without repeatedly scanning desktop files.
        let mut dark = icon.name.clone();
        dark_scene_icon(&mut dark);
        if dark != icon.name {
            if icon.name.starts_with("mixer-app:") {
                if phase >= 0.5 {
                    icon.name = dark;
                }
            } else {
                let step = (phase * 16.0).round() as u8;
                if step == 16 {
                    icon.name = dark;
                } else if step > 0 {
                    icon.name = format!("theme-ui:{step}:{}", icon.name);
                }
            }
        }
    }
    for child in &mut node.children {
        settings_scene_palette(child, phase);
    }
}
#[allow(dead_code)]
pub fn dark_settings_scene(node: &mut super::hierarchy::LayerNode) {
    settings_scene_palette(node, 1.0);
}
pub fn dark_scene_icon(name: &mut String) {
    if name.starts_with("mixer-app:")
        || matches!(
            name.as_str(),
            "filetype:settings-search"
                | "filetype:settings-clear"
                | "filetype:settings-nav-back"
                | "filetype:settings-nav-forward"
                | "filetype:settings-dropdown"
                | "filetype:settings-popup-arrows"
                | "filetype:settings-checkmark"
                | "filetype:settings-audio-mic"
                | "filetype:settings-audio-speaker"
                | "filetype:settings-audio-muted"
                | "filetype:settings-audio-mixed"
                | "filetype:settings-audio-headphones"
                | "filetype:settings-audio-display"
        )
    {
        *name = format!("dark-ui:{name}");
    }
}
fn dark_fill(c: [f32; 4], shadow: bool) -> [f32; 4] {
    if shadow || c[3] == 0.0 || c == CONTROL_THUMB {
        return c;
    }
    let [r, g, b, a] = c;
    if [r, g, b] == [0.0; 3] {
        // Low-opacity black represents separators/hover, not the modal scrim.
        return if a <= 0.15 {
            [0.90, 0.90, 0.95, a * 0.65]
        } else {
            c
        };
    }
    if (r - 0.28).abs() < 0.001 && (g - 0.34).abs() < 0.001 && (b - 0.39).abs() < 0.001 {
        return [0.83, 0.83, 0.90, a * 0.65];
    }
    // Preserve enough separation for the inactive slider and switch tracks.
    if c == [0.78, 0.79, 0.81, 1.0] {
        return [0.34, 0.34, 0.37, a];
    }
    if c == [0.85, 0.85, 0.86, 1.0] {
        return [0.28, 0.28, 0.31, a];
    }
    if c == [0.79, 0.79, 0.81, 1.0] {
        return [0.31, 0.31, 0.34, a];
    }
    if c == [0.87, 0.87, 0.88, 1.0] {
        return [0.32, 0.32, 0.35, a];
    }
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if min >= 0.74 && max - min <= 0.06 {
        let rgb = if c == [250.0 / 255.0, 250.0 / 255.0, 250.0 / 255.0, 1.0] {
            DARK_WINDOW
        } else if c == [237.0 / 255.0, 237.0 / 255.0, 238.0 / 255.0, 1.0] {
            DARK_SIDEBAR
        } else if c == [246.0 / 255.0, 246.0 / 255.0, 247.0 / 255.0, 1.0] {
            DARK_GROUP
        } else if min >= 0.98 {
            [0.205, 0.205, 0.225]
        } else if min >= 0.90 {
            [0.185, 0.185, 0.205]
        } else {
            let v = 0.20 + (0.90 - min) * 0.25;
            [v, v, v + 0.02]
        };
        return [rgb[0], rgb[1], rgb[2], a];
    }
    if r >= 0.74 && g >= 0.84 && b >= 0.95 {
        return [0.19, 0.32, 0.50, a];
    }
    c
}
#[cfg(test)]
mod dark_tests {
    use super::*;
    #[test]
    fn theme_interpolates_colors_without_changing_alpha_or_geometry() {
        let light = [250.0 / 255.0, 250.0 / 255.0, 250.0 / 255.0, 1.0];
        let dark = dark_fill(light, false);
        assert_eq!(mix_rgba(light, dark, 0.0), light);
        assert_eq!(mix_rgba(light, dark, 1.0), dark);
        let half = mix_rgba(light, dark, 0.5);
        assert!((half[0] - (light[0] + dark[0]) * 0.5).abs() < 0.00001);
        assert_eq!(half[3], 1.0);
        assert_eq!(
            mix_label([31, 31, 34, 255], [235, 235, 239, 255], 0.5),
            [133, 133, 137, 255]
        );
        let now = std::time::Instant::now();
        let duration = std::time::Duration::from_millis(200);
        let track = crate::animation::Track::new(0.0, 1.0, now, duration);
        assert_eq!(track.sample(now), (0.0, false));
        assert_eq!(track.sample(now + duration / 2), (0.5, false));
        assert_eq!(track.sample(now + duration), (1.0, true));
    }
    #[test]
    fn settings_dark_elevations_are_swapped_and_subtle() {
        let window = dark_fill([250.0 / 255.0, 250.0 / 255.0, 250.0 / 255.0, 1.0], false);
        let sidebar = dark_fill([237.0 / 255.0, 237.0 / 255.0, 238.0 / 255.0, 1.0], false);
        let group = dark_fill([246.0 / 255.0, 246.0 / 255.0, 247.0 / 255.0, 1.0], false);
        assert_eq!(window, [0.15, 0.15, 0.17, 1.0]);
        assert_eq!(sidebar, [0.115, 0.115, 0.13, 1.0]);
        assert!(group[0] > window[0] && group[0] - window[0] < 0.025);
        for fill in [[1.0; 4], [0.93, 0.93, 0.94, 1.0], [0.87, 0.88, 0.90, 1.0]] {
            let dark = dark_fill(fill, false);
            assert!(dark[0] > group[0] && dark[0] - group[0] < 0.07);
        }
        let line = dark_fill([0.28, 0.34, 0.39, 0.085], false);
        assert!(line[3] < 0.06);
    }
    #[test]
    fn dark_preserves_accents_thumbs_and_shadows() {
        assert_eq!(dark_fill(CONTROL_THUMB, false), CONTROL_THUMB);
        assert_eq!(
            dark_fill([0.0, 0.0, 0.0, 0.15], true),
            [0.0, 0.0, 0.0, 0.15]
        );
        let accent = [0.17, 0.43, 0.88, 1.0];
        assert_eq!(dark_fill(accent, false), accent);
        assert!(dark_fill([1.0; 4], false)[0] < 0.4);
        let mut photo = "wallpaper-photo:/tmp/example.png".to_owned();
        dark_scene_icon(&mut photo);
        assert_eq!(photo, "wallpaper-photo:/tmp/example.png");
        let p = Theme::Dark.apply(GlassParams::default());
        assert!(p.tint_rgb[0] < 0.2);
        assert_eq!(p.palette, Palette::DARK);
    }
}

// Contrast is a semantic palette choice, independent of geometry or opacity.
#[cfg(test)]
mod launcher_contrast_tests {
    use super::*;
    #[test]
    fn rim_and_labels_follow_appearance() {
        let light = Theme::Light.apply(GlassParams::default());
        let dark = Theme::Dark.apply(GlassParams::default());
        assert_eq!(light.outline_width, dark.outline_width);
        assert!(light.outline_rgb[0] < 0.42);
        assert!(dark.outline_rgb[0] > 0.8);
        assert!(dark.outline_opacity > 0.3);
        assert!(light.palette.foreground[0] < light.palette.secondary[0]);
        assert!(dark.palette.foreground[0] > dark.palette.secondary[0]);
        assert_eq!(light.palette.on_accent, [255; 3]);
        assert_eq!(dark.palette.on_accent, [255; 3]);
    }
}

#[cfg(test)]
mod inline_plate_tests {
    use super::*;
    #[test]
    fn light_plate_uses_dark_text_in_both_themes() {
        let primary = Palette::inline_plate_color(true);
        let secondary = Palette::inline_plate_color(false);
        assert_eq!(primary, Palette::color(Palette::LIGHT.foreground, 255));
        assert_eq!(secondary, Palette::color(Palette::LIGHT.secondary, 230));
        assert!(primary.r() < 64 && secondary.r() < 100);
    }
}
