//! User configuration, loaded once at startup from
//! `$XDG_CONFIG_HOME/hks-shell/config.toml` (fallback `~/.config/...`).
//!
//! Every field has a default equal to the current built-in value, so a missing
//! file — or a partial one — reproduces the shipped appearance. Only the
//! client-owned knobs live here; the compositor glass optics (blur/refraction)
//! are configured in `config/niri/hks-shell.kdl`, not readable by the client.

use serde::Deserialize;

use crate::renderer::GlassParams;

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub launcher: Launcher,
    pub glass: Glass,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    /// Search-panel width in logical px (height grows with results).
    pub width: i32,
    /// Vertical placement of the panel: 0.0 = top, 0.5 = centered.
    pub vertical_anchor: f32,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Glass {
    /// Backdrop tint as `#RRGGBB` (darkens the frost for contrast).
    pub tint: String,
    /// Base material alpha (how strongly the backdrop is darkened).
    pub opacity: f32,
    /// Corner radius of the client silhouette (matches the compositor clip).
    pub corner_radius: f32,
    pub edge_feather: f32,
    pub material_fade_width: f32,
    pub edge_alpha_scale: f32,
    pub border_width: f32,
    pub highlight_strength: f32,
    /// Continuous-corner smoothing per element (0 = plain circular arc, ~0.6–0.8
    /// = soft oval "squircle" corners like macOS Spotlight). Size-independent.
    pub corner_smoothing: f32,
    pub corner_smoothing_row: f32,
    pub corner_smoothing_card: f32,
    pub corner_smoothing_small: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            launcher: Launcher::default(),
            glass: Glass::default(),
        }
    }
}

impl Default for Launcher {
    fn default() -> Self {
        Self {
            width: 630,
            vertical_anchor: 0.45, // collapsed bar centered vertically (grows down)
        }
    }
}

impl Default for Glass {
    fn default() -> Self {
        // Glass Launcher spec: dark translucent tint rgba(26,29,35,0.58).
        Self {
            tint: "#050505".to_string(),
            opacity: 0.35,
            corner_radius: 27.5,
            edge_feather: 2.5,
            material_fade_width: 16.0,
            edge_alpha_scale: 1.0,
            border_width: 1.0,
            highlight_strength: 0.14, // subtle top inner highlight (spec)
            corner_smoothing: 0.6,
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
    pub fn glass_params(&self) -> GlassParams {
        GlassParams {
            radius: self.glass.corner_radius,
            edge_feather: self.glass.edge_feather,
            material_fade_width: self.glass.material_fade_width,
            edge_alpha_scale: self.glass.edge_alpha_scale,
            base_alpha: self.glass.opacity,
            border_width: self.glass.border_width,
            highlight_strength: self.glass.highlight_strength,
            tint_rgb: parse_hex(&self.glass.tint).unwrap_or([0.02, 0.02, 0.04]),
            corner_smoothing_panel: self.glass.corner_smoothing,
            corner_smoothing_row: self.glass.corner_smoothing_row,
            corner_smoothing_card: self.glass.corner_smoothing_card,
            corner_smoothing_small: self.glass.corner_smoothing_small,
        }
    }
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
    use super::parse_hex;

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
