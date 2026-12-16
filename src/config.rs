//! User configuration, loaded once at startup from
//! `$XDG_CONFIG_HOME/hks-shell/config.toml` (fallback `~/.config/...`).
//!
//! Every field has a default equal to the current built-in value, so a missing
//! file — or a partial one — reproduces the shipped appearance. Only the
//! client-owned knobs live here; the compositor glass optics (blur/refraction)
//! are configured in `config/niri/hks-shell.kdl`, not readable by the client.

use serde::Deserialize;

use crate::renderer::{
    GlassParams,
    theme::{Palette, Theme},
};

#[cfg(test)]
mod compatibility;
#[cfg(full_shell)]
mod shell;
#[cfg(full_shell)]
mod storage;
#[cfg(not(full_shell))]
use serde::de::{IgnoredAny as Sound, IgnoredAny as Notifications};
#[cfg(full_shell)]
pub(crate) use shell::*;

// Fixed launcher geometry; old config keys remain accepted for compatibility.
pub const LAUNCHER_WIDTH: i32 = 540;
pub const VERTICAL_ANCHOR: f32 = 0.45;
pub const CORNER_RADIUS: f32 = 27.0;
pub const CORNER_TRANSITION: f32 = 1.0;

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub launcher: Launcher,
    pub glass: Glass,
    // Both editions accept the same TOML. The launcher skips these tables
    // without building a notification history map or sound preferences.
    pub sound: Sound,
    pub notifications: Notifications,
}
#[derive(Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Launcher {
    /// Legacy key, accepted but ignored. See LAUNCHER_WIDTH.
    pub width: i32,
    /// Legacy key, accepted but ignored. See VERTICAL_ANCHOR.
    pub vertical_anchor: f32,
    /// Explicit settings UI override, independent of the legacy ignored key.
    pub position_percent: Option<u32>,
    /// Explicit additional filesystem roots; never followed implicitly.
    pub index_roots: Vec<std::path::PathBuf>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Glass {
    /// Backdrop tint as `#RRGGBB` (darkens the frost for contrast).
    pub tint: String,
    /// Base material alpha (how strongly the backdrop is darkened).
    #[serde(alias = "base_alpha")]
    pub opacity: f32,
    /// User override applied after the theme preset.
    pub reduce_transparency: bool,
    /// Explicit Appearance override; legacy opacity remains preset-owned.
    pub launcher_opacity: Option<u32>,
    /// Clear by default; Tinted increases glass material opacity.
    pub liquid_glass_tinted: bool,
    /// Continuous material density, 0 (Clear) to 100 (Tinted).
    pub liquid_glass_level: Option<u32>,
    /// False = Frosted Glass; true = Liquid Glass (clearer, refractive material).
    pub liquid_glass_enabled: bool,
    /// Legacy key, accepted but ignored. See CORNER_RADIUS.
    pub corner_radius: f32,
    pub edge_feather: f32,
    pub material_fade_width: f32,
    pub edge_alpha_scale: f32,
    pub border_width: f32,
    pub highlight_strength: f32,
    pub outline_width: f32,
    pub outline_opacity: f32,
    pub outline_color: String,
    pub shadow_opacity: f32,
    pub shadow_softness: f32,
    pub shadow_offset_y: f32,
    /// Continuous-corner smoothing per element (0 = plain circular arc, ~0.6–0.8
    /// = soft oval "squircle" corners like macOS Spotlight). Size-independent.
    pub corner_smoothing: f32,
    /// Legacy key, accepted but ignored. See CORNER_TRANSITION.
    pub corner_transition: f32,
    pub corner_smoothing_row: f32,
    pub corner_smoothing_card: f32,
    pub corner_smoothing_small: f32,
}

// These built-in defaults are the single source of truth for the shipped
// appearance; `config/default.toml` mirrors them value-for-value (the installer
// copies that file to the user's config). `shipped_config_matches_builtin_defaults`
// enforces that the two never drift apart again.
impl Default for Launcher {
    fn default() -> Self {
        Self {
            width: LAUNCHER_WIDTH,
            vertical_anchor: VERTICAL_ANCHOR, // just above centre (Spotlight-style), grows down
            position_percent: None,
            index_roots: Vec::new(),
        }
    }
}

impl Default for Glass {
    fn default() -> Self {
        Self {
            tint: "#05050A".to_string(),
            opacity: 0.30,
            reduce_transparency: false,
            launcher_opacity: None,
            liquid_glass_tinted: false,
            liquid_glass_level: None,
            liquid_glass_enabled: false,
            corner_radius: CORNER_RADIUS, // total smoothed corner extent
            edge_feather: 0.75,
            material_fade_width: 20.0,
            edge_alpha_scale: 1.0, // keep material uniform up to the edge
            border_width: 10.0,
            highlight_strength: 0.0, // no directional glow by default
            corner_smoothing: 0.6,
            corner_transition: CORNER_TRANSITION,
            outline_width: 0.9,
            outline_opacity: 0.35,
            outline_color: "#FFFFFF".to_string(),
            shadow_opacity: 0.16,
            shadow_softness: 14.0,
            shadow_offset_y: 4.0,
            corner_smoothing_row: 0.7,
            corner_smoothing_card: 0.8,
            corner_smoothing_small: 0.4,
        }
    }
}

fn section<T: serde::de::DeserializeOwned + Default>(table: &mut toml::Table, key: &str) -> T {
    let Some(value) = table.remove(key) else {
        return T::default();
    };
    serde_ignored::deserialize(value, |path| {
        log::warn!(
            "event=config_unknown_key section={key} key={:?}",
            path.to_string()
        );
    })
    .unwrap_or_else(|error| {
        log::warn!(
            "event=config_invalid_section section={key} error={:?}",
            error.message()
        );
        T::default()
    })
}

/// Only used after a syntax error. Reparse independent top-level tables with
/// the normal TOML parser. Keep nested per-app preferences with notifications.
/// Never use these fragments to write the user's file.
fn recover_tables(text: &str) -> toml::Table {
    let mut result = toml::Table::new();
    let mut root = "";
    let mut block = String::new();
    for line in text.split_inclusive('\n') {
        if let Some(header) = line.trim_start().strip_prefix('[') {
            // Even a missing closing bracket starts a new section. A dotted
            // table may also introduce its parent without an explicit header.
            let name = header.split([']', '#']).next().unwrap_or_default().trim();
            let (key, nested) = name
                .split_once('.')
                .map_or((name, false), |(key, _)| (key.trim(), true));
            if !nested || key != root {
                if let Ok(table) = block.parse::<toml::Table>() {
                    result.extend(table);
                }
                block.clear();
                root = key;
            }
        }
        block.push_str(line);
    }
    if let Ok(table) = block.parse::<toml::Table>() {
        result.extend(table);
    }
    result
}

impl Config {
    /// Unknown keys from another release are preserved by the editor. A bad
    /// value only resets the section containing it. Recovery is read-only.
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                log::warn!("event=config_read_failed path={path:?} error={e:?}");
                Self::default()
            }
        }
    }

    fn parse(text: &str) -> Self {
        let mut table = match text.parse::<toml::Table>() {
            Ok(table) => table,
            Err(error) => {
                log::warn!("event=config_invalid_syntax error={:?}", error.message());
                recover_tables(text)
            }
        };
        let config = Self {
            theme: section(&mut table, "theme"),
            launcher: section(&mut table, "launcher"),
            glass: section(&mut table, "glass"),
            #[cfg(full_shell)]
            sound: section(&mut table, "sound"),
            #[cfg(full_shell)]
            notifications: section(&mut table, "notifications"),
            #[cfg(not(full_shell))]
            sound: Sound,
            #[cfg(not(full_shell))]
            notifications: Notifications,
        };
        #[cfg(not(full_shell))]
        {
            table.remove("sound");
            table.remove("notifications");
        }
        for key in table.keys() {
            log::warn!("event=config_unknown_key key={key:?}");
        }
        config
    }

    /// Client-side glass appearance derived from the config.
    pub fn launcher_width(&self) -> i32 {
        LAUNCHER_WIDTH
    }
    pub fn vertical_anchor(&self) -> f32 {
        self.launcher
            .position_percent
            .map(|v| v.clamp(20, 60) as f32 / 100.0)
            .unwrap_or(VERTICAL_ANCHOR)
    }
    #[cfg(full_shell)]
    pub fn position_percent(&self) -> u32 {
        (self.vertical_anchor() * 100.0).round() as u32
    }

    /// Preserve the original 82% default, and migrate the old Tinted preset.
    pub fn liquid_glass_level(&self) -> u32 {
        self.glass
            .liquid_glass_level
            .unwrap_or(if self.glass.liquid_glass_tinted {
                100
            } else {
                75
            })
            .min(100)
    }
    pub fn glass_params(&self) -> GlassParams {
        let mut params = self.theme.apply(GlassParams {
            palette: Palette::LIGHT,
            radius: CORNER_RADIUS,
            edge_feather: self.glass.edge_feather,
            material_fade_width: self.glass.material_fade_width,
            edge_alpha_scale: self.glass.edge_alpha_scale,
            base_alpha: self.glass.opacity,
            border_width: self.glass.border_width,
            highlight_strength: self.glass.highlight_strength,
            tint_rgb: parse_hex(&self.glass.tint).unwrap_or([0.02, 0.02, 0.04]),
            corner_smoothing_panel: self.glass.corner_smoothing,
            corner_transition: CORNER_TRANSITION,
            outline_width: self.glass.outline_width.clamp(0.0, 3.0),
            outline_opacity: self.glass.outline_opacity.clamp(0.0, 1.0),
            outline_rgb: parse_hex(&self.glass.outline_color).unwrap_or([1.0; 3]),
            shadow_opacity: self.glass.shadow_opacity.clamp(0.0, 1.0),
            shadow_softness: self.glass.shadow_softness.clamp(1.0, 18.0),
            shadow_offset_y: self.glass.shadow_offset_y.clamp(0.0, 5.0),
            corner_smoothing_row: self.glass.corner_smoothing_row,
            corner_smoothing_card: self.glass.corner_smoothing_card,
            corner_smoothing_small: self.glass.corner_smoothing_small,
        });
        let density = self.liquid_glass_level() as f32 / 100.0;
        // A wide, visible material range rather than the old 12-point change.
        params.base_alpha =
            if self.glass.liquid_glass_level.is_none() && !self.glass.liquid_glass_tinted {
                0.82
            } else if density >= 1.0 {
                0.94
            } else {
                0.46 + 0.48 * density
            };
        // Frosted is a diffusive material, not a weak refractive lens.
        params.highlight_strength = 0.0;
        if self.glass.liquid_glass_enabled {
            // Keep text readable over detailed backgrounds even with light blur.
            params.base_alpha = 0.42 + 0.36 * density;
            params.highlight_strength = 0.26 - 0.12 * density;
        }
        if let Some(value) = self.glass.launcher_opacity {
            params.base_alpha = value.clamp(35, 100) as f32 / 100.0;
        }
        if self.glass.reduce_transparency {
            params.base_alpha = 1.0;
            params.highlight_strength = 0.0;
        }
        params
    }
}

/// Path to the user config file (may not exist).
pub fn path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("hks-shell").join("config.toml"))
}

/// Parse `#RRGGBB` into linear-ish 0..1 components (as the shader consumes them).
/// Returns `None` on anything malformed — including non-ASCII input: parsing the
/// whole 6-char string at once (rather than slicing `&hex[0..2]`) avoids
/// panicking on a multi-byte char that straddles a byte-index boundary.
fn parse_hex(hex: &str) -> Option<[f32; 3]> {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let packed = u32::from_str_radix(hex, 16).ok()?;
    let r = (packed >> 16) & 0xFF;
    let g = (packed >> 8) & 0xFF;
    let b = packed & 0xFF;
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

#[cfg(test)]
mod tests {
    use super::{Config, parse_hex};

    #[test]
    fn new_keys_and_bad_types_do_not_reset_other_sections() {
        let cfg = Config::parse(
            r#"
            theme = "dark"
            future = true
            [launcher]
            position_percent = 54
            animation = "new"
            [glass]
            launcher_opacity = "typo"
            [notifications]
            history = false
            future_option = 7
        "#,
        );
        assert_eq!(cfg.theme, super::Theme::Dark);
        assert_eq!(cfg.launcher.position_percent, Some(54));
        assert_eq!(cfg.glass, super::Glass::default());
        #[cfg(full_shell)]
        assert!(!cfg.notifications.history);
    }

    #[test]
    fn broken_table_syntax_preserves_valid_neighbors() {
        let cfg = Config::parse(
            r#"
            theme = "dark"
            [launcher]
            position_percent = [
            [glass] # user preference
            base_alpha = 0.6
            [notifications]
            sounds = false
            [notifications.apps.browser]
            banners = false
        "#,
        );
        assert_eq!(cfg.theme, super::Theme::Dark);
        assert_eq!(cfg.launcher, super::Launcher::default());
        assert_eq!(cfg.glass.opacity, 0.6);
        #[cfg(full_shell)]
        {
            assert!(!cfg.notifications.sounds);
            assert!(!cfg.notifications.apps["browser"].banners);
        }
    }

    #[test]
    fn unfinished_header_keeps_the_preceding_table() {
        let cfg = Config::parse(
            r#"
            theme = "dark"
            [launcher]
            position_percent = 54
            [glass
            opacity = 0.6
            [notifications.apps.browser]
            sounds = false
        "#,
        );
        assert_eq!(cfg.theme, super::Theme::Dark);
        assert_eq!(cfg.launcher.position_percent, Some(54));
        assert_eq!(cfg.glass, super::Glass::default());
        #[cfg(full_shell)]
        assert!(!cfg.notifications.apps["browser"].sounds);
    }

    #[test]
    fn recovery_reader_accepts_shipped_and_legacy_configs() {
        for text in [
            include_str!("../config/default.toml"),
            "theme='macos-style'\n[glass]\nbase_alpha=0.1",
        ] {
            assert_eq!(Config::parse(text), toml::from_str(text).unwrap());
        }
    }

    #[test]
    fn shell_preferences_do_not_override_launcher_settings() {
        let config: Config = toml::from_str(
            r#"
            theme = "dark"
            [launcher]
            position_percent = 55
            [sound]
            interface_sounds = true
            [notifications.apps.browser]
            sounds = false
        "#,
        )
        .unwrap();
        assert_eq!(config.theme, super::Theme::Dark);
        assert_eq!(config.vertical_anchor(), 0.55);
        #[cfg(full_shell)]
        {
            assert!(config.sound.interface_sounds);
            assert!(!config.notifications.apps["browser"].sounds);
        }
    }

    #[test]
    fn shipped_config_matches_builtin_defaults() {
        // The shipped `config/default.toml` must reproduce the built-in look
        // exactly, so a fresh install (which copies that file) and a missing
        // config (which falls back to `Config::default`) render identically.
        let shipped: Config =
            toml::from_str(include_str!("../config/default.toml")).expect("default.toml parses");
        assert_eq!(shipped, Config::default());
    }

    #[test]
    fn preset_and_fixed_geometry_override_legacy_keys() {
        let c:Config=toml::from_str("theme = \"macos-style\"\n[launcher]\nwidth=800\nvertical_anchor=0.8\n[glass]\nbase_alpha = 0.1\ntint = \"#000000\"\ncorner_radius=10.0\ncorner_transition = 0.5").unwrap();
        let p = c.glass_params();
        assert_eq!(p.base_alpha, 0.82);
        assert_eq!(p.corner_transition, 1.0);
        assert_eq!(p.radius, 27.0);
        assert_eq!(c.launcher_width(), 540);
        assert_eq!(c.vertical_anchor(), 0.45);
        assert_eq!(p.palette.foreground, [24, 33, 40]);
    }
    #[test]
    fn light_theme_accepts_old_name() {
        let light: Config = toml::from_str("theme = \"light\"").unwrap();
        let old: Config = toml::from_str("theme = \"macos-style\"").unwrap();
        assert_eq!(light.theme, super::Theme::Light);
        assert_eq!(old.theme, light.theme);
    }
    #[test]
    fn parses_valid_hex() {
        assert_eq!(parse_hex("#000000"), Some([0.0, 0.0, 0.0]));
        assert_eq!(parse_hex("ffffff"), Some([1.0, 1.0, 1.0]));
        let [r, g, b] = parse_hex("#FF8000").unwrap();
        assert!((r - 1.0).abs() < 1e-6 && (b - 0.0).abs() < 1e-6);
        assert!((g - 128.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn rejects_malformed_without_panicking() {
        // 6 bytes but not 6 hex digits, and — crucially — a multi-byte char
        // ("€" is 3 bytes) so `&hex[0..2]` would have split a char boundary and
        // panicked under the old slicing implementation.
        assert_eq!(parse_hex("a€aa"), None); // 1+3+1+1 = 6 bytes
        assert_eq!(parse_hex("привет"), None);
        assert_eq!(parse_hex("#12"), None); // too short
        assert_eq!(parse_hex("gggggg"), None); // non-hex ASCII
    }
}
