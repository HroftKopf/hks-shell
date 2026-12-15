//! Full Shell preferences and atomic config edits.
use super::{Config, Theme, path};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default)]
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
#[serde(default)]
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
#[serde(default)]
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
    // Explicit changes to the shared material or density supersede the
    // old per-launcher override. Other edits must keep it intact.
    if section == "glass" && matches!(key, "liquid_glass_enabled" | "liquid_glass_level") {
        table.remove("launcher_opacity");
    }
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
    update_setting_text(
        text,
        "glass",
        "liquid_glass_enabled",
        toml_edit::value(liquid),
    )
}
pub(crate) fn set_liquid_glass_level(level: u32) -> Result<(), String> {
    edit_config(|text| liquid_glass_level_text(text, level))
}
fn liquid_glass_level_text(text: &str, level: u32) -> Result<String, String> {
    update_setting_text(
        text,
        "glass",
        "liquid_glass_level",
        toml_edit::value(i64::from(level.min(100))),
    )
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

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn full_shell_edits_keep_legacy_overrides_until_material_changes() {
        let start = super::super::compatibility::LEGACY;
        let positioned = super::update_position_text(start, 52).unwrap();
        let edited =
            super::notification_app_text(&positioned, "org.example.Music", "sounds", true).unwrap();
        let cfg = Config::parse(&edited);
        assert_eq!(cfg.vertical_anchor(), 0.52);
        assert_eq!(cfg.glass_params().base_alpha, 0.68);
        assert!(cfg.notifications.apps["org.example.Music"].sounds);
        for material in [
            super::glass_material_text(&edited, true).unwrap(),
            super::liquid_glass_level_text(&edited, 33).unwrap(),
        ] {
            let config = Config::parse(&material);
            assert!(config.glass.launcher_opacity.is_none());
            assert_eq!(config.sound, cfg.sound);
            assert_eq!(config.notifications, cfg.notifications);
            assert_eq!(config.launcher, cfg.launcher);
            assert!(material.contains("# keep my comment"));
            let doc = material.parse::<toml::Table>().unwrap();
            assert_eq!(doc["future"]["version"].as_integer(), Some(7));
            assert_eq!(doc["glass"]["new_knob"].as_bool(), Some(true));
        }
    }

    #[test]
    fn older_editor_preserves_future_keys_and_rejects_broken_values() {
        let input = "future = 1\n[glass]\nfuture_option = 'on' # keep\n";
        let result = super::update_position_text(input, 55).unwrap();
        assert!(result.contains(input));
        assert!(super::update_position_text("[glass]\nopacity='broken'", 55).is_err());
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
