//! Built-in appearance presets. Geometry and animation do not belong here.
//! Additional light/dark palettes can be added here.
use super::GlassParams;
#[cfg(not(feature = "launcher-only"))]
mod shell;
use glyphon::Color;
use serde::Deserialize;
#[cfg(not(feature = "launcher-only"))]
pub(crate) use shell::*;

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
    #[cfg(not(feature = "launcher-only"))]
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
