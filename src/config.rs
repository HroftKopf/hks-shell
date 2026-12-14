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

// Fixed launcher geometry; old config keys remain accepted for compatibility.
pub const LAUNCHER_WIDTH: i32 = 540;
pub const VERTICAL_ANCHOR: f32 = 0.45;
pub const CORNER_RADIUS: f32 = 27.0;
pub const CORNER_TRANSITION: f32 = 1.0;

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: Theme,
    pub launcher: Launcher,
    pub glass: Glass,
    pub sound: Sound,
    pub notifications: Notifications,
}
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Notifications {
    pub enabled: bool,
    pub sounds: bool,
    pub reduce_motion: bool,
    pub dnd: bool,
    pub history: bool,
    pub previews: bool,
    pub position: String,
    pub duration: u32,
    pub max_visible: u32,
    pub apps: std::collections::BTreeMap<String, NotificationApp>,
}
impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            sounds: true,
            reduce_motion: false,
            dnd: false,
            history: true,
            previews: true,
            position: "top-right".into(),
            duration: 5,
            max_visible: 3,
            apps: Default::default(),
        }
    }
}
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationApp {
    pub enabled: bool,
    pub sounds: bool,
    pub banners: bool,
    pub history: bool,
}
impl Default for NotificationApp {
    fn default() -> Self {
        Self {
            enabled: true,
            sounds: true,
            banners: true,
            history: true,
        }
    }
}
impl Notifications {
    pub fn position(&self) -> &str {
        match self.position.as_str() {
            "top-left" | "bottom-left" | "bottom-right" => &self.position,
            _ => "top-right",
        }
    }
}
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    pub interface_sounds: bool,
    pub alert_volume: u32,
    pub alert_sound: String,
}
impl Default for Sound {
    fn default() -> Self {
        Self {
            interface_sounds: false,
            alert_volume: 50,
            alert_sound: "default".into(),
        }
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    /// Legacy key, accepted but ignored. See LAUNCHER_WIDTH.
    pub width: i32,
    /// Legacy key, accepted but ignored. See VERTICAL_ANCHOR.
    pub vertical_anchor: f32,
    /// Explicit settings UI override, independent of the legacy ignored key.
    pub position_percent: Option<u32>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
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

impl Config {
    /// Load the config, falling back to defaults if the file is missing or
    /// invalid (a parse error is logged, not fatal).
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => return Self::default(), // no file → defaults
        };
        match toml::from_str(&text) {
            Ok(config) => config,
            Err(err) => {
                eprintln!("hks-shell: ignoring invalid {}: {err}", path.display());
                Self::default()
            }
        }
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

/// Edit one key without rewriting unrelated settings or TOML comments.
pub(crate) fn update_position_text(text: &str, percent: u32) -> Result<String, String> {
    update_setting_text(
        text,
        "launcher",
        "position_percent",
        toml_edit::value(i64::from(percent.clamp(20, 60))),
    )
}
fn update_setting_text(
    text: &str,
    section: &str,
    key: &str,
    value: toml_edit::Item,
) -> Result<String, String> {
    toml::from_str::<Config>(text).map_err(|e| format!("Invalid existing configuration: {e}"))?;
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    if doc.get(section).is_none() {
        doc[section] = toml_edit::Item::Table(toml_edit::Table::new());
    }
    let table = doc
        .get_mut(section)
        .and_then(|i| i.as_table_like_mut())
        .ok_or("Invalid configuration table")?;
    table.insert(key, value);
    let output = doc.to_string();
    toml::from_str::<Config>(&output).map_err(|e| e.to_string())?;
    Ok(output)
}
fn toggle_transparency_text(text: &str) -> Result<String, String> {
    let config = toml::from_str::<Config>(text)
        .map_err(|e| format!("Invalid existing configuration: {e}"))?;
    update_setting_text(
        text,
        "glass",
        "reduce_transparency",
        toml_edit::value(!config.glass.reduce_transparency),
    )
}

/// Save atomically in the same directory; an invalid existing file is never
/// replaced. Preserve existing file permissions and report filesystem errors.
pub(crate) fn save_position(percent: u32) -> Result<(), String> {
    edit_config(|text| update_position_text(text, percent))
}
fn theme_text(text: &str, theme: Theme) -> Result<String, String> {
    toml::from_str::<Config>(text).map_err(|e| e.to_string())?;
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    doc["theme"] = toml_edit::value(theme.key());
    let out = doc.to_string();
    toml::from_str::<Config>(&out).map_err(|e| e.to_string())?;
    Ok(out)
}
pub(crate) fn set_theme(theme: Theme) -> Result<(), String> {
    edit_config(|text| theme_text(text, theme))
}
pub(crate) fn set_glass_material(liquid: bool) -> Result<(), String> {
    edit_config(|text| glass_material_text(text, liquid))
}
fn glass_material_text(text: &str, liquid: bool) -> Result<String, String> {
    let out = update_setting_text(
        text,
        "glass",
        "liquid_glass_enabled",
        toml_edit::value(liquid),
    )?;
    let mut doc = out
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    if let Some(table) = doc.get_mut("glass").and_then(|i| i.as_table_like_mut()) {
        table.remove("launcher_opacity");
    }
    let out = doc.to_string();
    toml::from_str::<Config>(&out).map_err(|e| e.to_string())?;
    Ok(out)
}
pub(crate) fn set_liquid_glass_level(level: u32) -> Result<(), String> {
    edit_config(|text| liquid_glass_level_text(text, level))
}
fn liquid_glass_level_text(text: &str, level: u32) -> Result<String, String> {
    let out = update_setting_text(
        text,
        "glass",
        "liquid_glass_level",
        toml_edit::value(i64::from(level.min(100))),
    )?;
    let mut doc = out
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    // The shared Appearance slider takes priority over an old manual override.
    if let Some(table) = doc.get_mut("glass").and_then(|i| i.as_table_like_mut()) {
        table.remove("launcher_opacity");
    }
    let out = doc.to_string();
    toml::from_str::<Config>(&out).map_err(|e| e.to_string())?;
    Ok(out)
}
pub(crate) fn set_launcher_opacity(percent: u32) -> Result<(), String> {
    edit_config(|text| {
        update_setting_text(
            text,
            "glass",
            "launcher_opacity",
            toml_edit::value(i64::from(percent.clamp(35, 100))),
        )
    })
}
pub(crate) fn toggle_reduce_transparency() -> Result<(), String> {
    edit_config(toggle_transparency_text)
}
pub(crate) fn set_notification(key: &str, value: toml_edit::Item) -> Result<(), String> {
    edit_config(|text| update_setting_text(text, "notifications", key, value))
}
pub(crate) fn set_notification_app(key: &str, field: &str, on: bool) -> Result<(), String> {
    if key.is_empty()
        || key.len() > 320
        || !matches!(field, "enabled" | "sounds" | "banners" | "history")
    {
        return Err("Invalid application setting".into());
    }
    edit_config(|text| notification_app_text(text, key, field, on))
}
fn notification_app_text(text: &str, key: &str, field: &str, on: bool) -> Result<String, String> {
    toml::from_str::<Config>(text).map_err(|e| e.to_string())?;
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    fn update(
        table: &mut dyn toml_edit::TableLike,
        path: &[&str],
        field: &str,
        on: bool,
    ) -> Result<(), String> {
        if let Some((part, rest)) = path.split_first() {
            if table.get(part).is_none() {
                table.insert(part, toml_edit::Item::Table(toml_edit::Table::new()));
            }
            let child = table
                .get_mut(part)
                .and_then(|i| i.as_table_like_mut())
                .ok_or("Invalid application settings table")?;
            update(child, rest, field, on)
        } else {
            table.insert(field, toml_edit::value(on));
            Ok(())
        }
    }
    update(
        doc.as_table_mut(),
        &["notifications", "apps", key],
        field,
        on,
    )?;
    let out = doc.to_string();
    toml::from_str::<Config>(&out).map_err(|e| e.to_string())?;
    Ok(out)
}
pub(crate) fn save_sound(sound: &Sound) -> Result<(), String> {
    edit_config(|text| {
        let text = update_setting_text(
            text,
            "sound",
            "interface_sounds",
            toml_edit::value(sound.interface_sounds),
        )?;
        let text = update_setting_text(
            &text,
            "sound",
            "alert_volume",
            toml_edit::value(i64::from(sound.alert_volume.min(100))),
        )?;
        update_setting_text(
            &text,
            "sound",
            "alert_sound",
            toml_edit::value(sound.alert_sound.clone()),
        )
    })
}
fn edit_config(edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = path().ok_or("Configuration path is unavailable")?;
    let parent = path
        .parent()
        .ok_or("Configuration directory is unavailable")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let original = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let output = edit(&original)?;
    let permissions = std::fs::metadata(&path).ok().map(|m| m.permissions());
    let tmp = parent.join(format!(".config.toml.settings-{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| -> std::io::Result<()> {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(output.as_bytes())?;
        file.sync_all()?;
        // Do not overwrite a concurrent external edit.
        let current = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        if current != original {
            return Err(std::io::Error::other(
                "Configuration changed externally; retry",
            ));
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}

/// Path to the user config file (may not exist).
pub fn path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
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
    fn settings_position_preserves_legacy_defaults_and_comments() {
        let input =
            "# keep this comment\n[launcher]\nvertical_anchor = 0.8\n[glass]\nopacity = 0.4\n";
        let text = super::update_position_text(input, 55).unwrap();
        assert!(text.contains("# keep this comment"));
        let config: Config = toml::from_str(&text).unwrap();
        assert_eq!(config.position_percent(), 55);
        assert_eq!(config.launcher.vertical_anchor, 0.8);
        assert_eq!(config.glass.opacity, 0.4);
        assert!(super::update_position_text("invalid = [", 45).is_err());
        let empty = super::update_position_text("", 99).unwrap();
        assert_eq!(
            toml::from_str::<Config>(&empty).unwrap().position_percent(),
            60
        );
    }
    #[test]
    fn transparency_override_toggles_after_preset() {
        let original = "# preserve\n[launcher]\nposition_percent=55\n[glass]\nopacity=0.4\n";
        let on = super::toggle_transparency_text(original).unwrap();
        let config: Config = toml::from_str(&on).unwrap();
        assert!(on.contains("# preserve"));
        assert!(config.glass.reduce_transparency);
        assert_eq!(config.glass_params().base_alpha, 1.0);
        assert_eq!(config.position_percent(), 55);
        assert_eq!(config.glass.opacity, 0.4);
        let off = super::toggle_transparency_text(&on).unwrap();
        assert_eq!(
            toml::from_str::<Config>(&off)
                .unwrap()
                .glass_params()
                .base_alpha,
            0.82
        );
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

#[cfg(test)]
mod notification_tests {
    use super::*;
    #[test]
    fn app_keys_are_literal_and_preferences_survive_edits() {
        let src = "# Keep me\n[notifications]\nduration = 8\n";
        let a = notification_app_text(src, "org.example.App", "sounds", false).unwrap();
        let b = notification_app_text(&a, "org.example.App", "history", false).unwrap();
        let cfg: Config = toml::from_str(&b).unwrap();
        assert_eq!(cfg.notifications.duration, 8);
        let app = &cfg.notifications.apps["org.example.App"];
        assert!(!app.sounds && !app.history && app.enabled && app.banners);
        assert!(b.contains("# Keep me"));
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;
    #[test]
    fn theme_edit_preserves_unrelated_values_and_comments() {
        let text = "# preserve\n[glass]\nlauncher_opacity=65\n";
        let result = theme_text(text, Theme::Dark).unwrap();
        let config: Config = toml::from_str(&result).unwrap();
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.glass_params().base_alpha, 0.65);
        assert!(result.contains("# preserve"));
        let light = theme_text(&result, Theme::Light).unwrap();
        let config: Config = toml::from_str(&light).unwrap();
        assert_eq!(config.theme, Theme::Light);
        assert_eq!(config.glass_params().base_alpha, 0.65);
    }
}

#[cfg(test)]
mod liquid_glass_tests {
    #[test]
    fn material_switch_preserves_density_and_selects_clearer_launcher() {
        use super::*;
        let before = "[glass]\nliquid_glass_level=50\nlauncher_opacity=95\n";
        let liquid: Config = toml::from_str(&glass_material_text(before, true).unwrap()).unwrap();
        let frost: Config = toml::from_str(&glass_material_text(before, false).unwrap()).unwrap();
        assert!(liquid.glass.liquid_glass_enabled);
        assert!(!frost.glass.liquid_glass_enabled);
        assert_eq!(liquid.liquid_glass_level(), 50);
        assert_eq!(liquid.glass.launcher_opacity, None);
        assert!(liquid.glass_params().base_alpha < frost.glass_params().base_alpha);
        assert!(liquid.glass_params().highlight_strength > frost.glass_params().highlight_strength);
    }
    use super::*;
    #[test]
    fn preset_persists_without_changing_explicit_opacity() {
        let clear: Config = toml::from_str("").unwrap();
        assert!(!clear.glass.liquid_glass_tinted);
        let text = update_setting_text(
            "# keep\n[glass]\n",
            "glass",
            "liquid_glass_tinted",
            toml_edit::value(true),
        )
        .unwrap();
        assert!(text.contains("# keep"));
        let tinted: Config = toml::from_str(&text).unwrap();
        assert!(tinted.glass.liquid_glass_tinted);
        assert!(tinted.glass_params().base_alpha >= 0.94);
        let text =
            update_setting_text(&text, "glass", "launcher_opacity", toml_edit::value(70)).unwrap();
        let custom: Config = toml::from_str(&text).unwrap();
        assert_eq!(custom.glass_params().base_alpha, 0.70);
    }
}

#[cfg(test)]
mod density_tests {
    use super::*;
    #[test]
    fn appearance_density_takes_priority_and_interpolates_launcher() {
        let text = liquid_glass_level_text("[glass]\nlauncher_opacity=70\n", 50).unwrap();
        let config: Config = toml::from_str(&text).unwrap();
        assert_eq!(config.glass.liquid_glass_level, Some(50));
        assert_eq!(config.glass.launcher_opacity, None);
        assert!((config.glass_params().base_alpha - 0.70).abs() < 0.00001);
        let clear: Config = toml::from_str(&liquid_glass_level_text("", 0).unwrap()).unwrap();
        let tinted: Config = toml::from_str(&liquid_glass_level_text("", 100).unwrap()).unwrap();
        let a = clear.glass_params();
        let b = tinted.glass_params();
        assert_eq!(a.base_alpha, 0.46);
        assert_eq!(b.base_alpha, 0.94);
        assert_eq!(a.highlight_strength, 0.0);
        assert_eq!(b.highlight_strength, 0.0);
        let clear_liquid: Config =
            toml::from_str("[glass]\nliquid_glass_enabled=true\nliquid_glass_level=0\n").unwrap();
        let tinted_liquid: Config =
            toml::from_str("[glass]\nliquid_glass_enabled=true\nliquid_glass_level=100\n").unwrap();
        assert!(
            clear_liquid.glass_params().highlight_strength
                > tinted_liquid.glass_params().highlight_strength
        );
        assert!(tinted_liquid.glass_params().highlight_strength > 0.0);
        let reduced: Config =
            toml::from_str("[glass]\nliquid_glass_level=0\nreduce_transparency=true\n").unwrap();
        assert_eq!(reduced.glass_params().base_alpha, 1.0);
        assert_eq!(reduced.glass_params().highlight_strength, 0.0);
        assert_eq!(Config::default().liquid_glass_level(), 75);
    }
}
